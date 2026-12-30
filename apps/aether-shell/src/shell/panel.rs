//! One layered window (PAN) for Start, Quick Settings, Wi-Fi, Battery and Calendar.
use super::prelude::*;
use std::time::Instant;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;

pub use super::pill_state::PanHitRec;

const PAN_HIT_EMPTY: PanHitRec = PanHitRec {
    r: D2D_RECT_F { left: 0.0, top: 0.0, right: 0.0, bottom: 0.0 },
    id: 0,
};

pub static PAN_HIT: SyncCell<RefCell<[PanHitRec; PAN_MAXHIT as usize]>> =
    SyncCell::new(RefCell::new([PAN_HIT_EMPTY; PAN_MAXHIT as usize]));
pub static PAN_DOWN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static PAN_TRACK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static PAN_T: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(1.0));
pub static PAN_T0: SyncCell<Cell<Option<Instant>>> = SyncCell::new(Cell::new(None));
pub static PAN_ANCHOR: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static PAN_BAR: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// The edge of the taskbar it was opened from: 0 bottom, 1 top, 2 left, 3 right.
static PAN_EDGE_FROM: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static PAN_ANIM_BOOST: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static PAN_SUB_BOOST: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
const PAN_ANIM_MS: f32 = 180.0;

fn pan_boost_set(on: bool) {
    let was = PAN_ANIM_BOOST.get();
    if on && !was {
        PAN_ANIM_BOOST.set(true);
        aether_core::anim::boost_begin();
    } else if !on && was {
        PAN_ANIM_BOOST.set(false);
        aether_core::anim::boost_end();
    }
}

pub fn panel_sub_anim_kick() {
    let pan = PAN.get();
    if pan.0.is_null() || PANEL_OPEN.get() != PN_QS {
        return;
    }
    if !PAN_SUB_BOOST.get() {
        PAN_SUB_BOOST.set(true);
        aether_core::anim::boost_begin();
    }
    aether_core::anim::beat(pan, 3);
}

fn pan_sub_anim_stop() {
    let pan = PAN.get();
    if !pan.0.is_null() {
        aether_core::anim::beat_end(pan, 3);
    }
    if PAN_SUB_BOOST.get() {
        PAN_SUB_BOOST.set(false);
        aether_core::anim::boost_end();
    }
}

fn pan_m() -> i32 {
    s(PAN_MARGIN as f32)
}

// quartic ease-out
fn pan_ease() -> f32 {
    aether_core::anim::ease_panel(PAN_T.get())
}

// A click box in the content's own coordinates.
pub fn pan_hit(l: f32, t: f32, r: f32, b: f32, id: i32) {
    let n = PAN_N_HIT.get();
    if n >= PAN_MAXHIT {
        return;
    }
    PAN_HIT.borrow_mut()[n as usize] = PanHitRec { r: rf(l, t, r, b), id };
    PAN_N_HIT.set(n + 1);
}

// Registers a click box and draws its hover/pressed layer. calendar.rs uses it too.
pub fn pan_hover(l: f32, t: f32, r: f32, b: f32, rad: f32, id: i32) {
    pan_hit(l, t, r, b, id);
    let pal = *PALETTE.borrow();
    if PAN_DOWN.get() == id {
        fill_rr(l, t, r, b, rad, pal.press, 1.0);
    } else if PAN_HOV.get() == id {
        fill_rr(l, t, r, b, rad, pal.hover, 1.0);
    }
}

pub fn pan_hit_at(x: i32, y: i32) -> i32 {
    let m = pan_m();
    let lx = (x - m) as f32;
    let ly = (y - m) as f32;
    let n = PAN_N_HIT.get() as usize;
    let hits = PAN_HIT.borrow();
    for i in (0..n).rev() {
        let r = hits[i].r;
        if lx >= r.left && lx < r.right && ly >= r.top && ly < r.bottom {
            return hits[i].id;
        }
    }
    -1
}

// A soft shadow without a GPU blur: 4 calibrated layers (2x faster in Software D2D with identical falloff).
fn pan_shadow(w: f32, h: f32, rad: f32) {
    let pal = *PALETTE.borrow();
    for (i, a) in [(1, 0.14f32), (3, 0.11), (5, 0.08), (7, 0.05)] {
        let e = sf((i * 2) as f32);
        fill_rr(-e, -e + sf(5.0), w + e, h + e + sf(5.0), rad + e, pal.shadow, a);
    }
}

fn panel_content(w: f32, h: f32) {
    match PANEL_OPEN.get() {
        PN_START => start_draw(w, h),
        PN_QS => qs_draw(w, h),
        PN_WIFI => wifi_draw(w, h),
        PN_BATT => batt_draw(w, h),
        PN_CAL => cal_draw(w, h),
        _ => {}
    }
}

pub fn panel_measure(id: i32, cw: &mut i32, ch: &mut i32) {
    *cw = 0;
    *ch = 0;
    match id {
        PN_START => start_measure(cw, ch),
        PN_QS => qs_measure(cw, ch),
        PN_WIFI => wifi_measure(cw, ch),
        PN_BATT => batt_measure(cw, ch),
        PN_CAL => cal_measure(cw, ch),
        _ => {}
    }
}

pub fn panel_activate(id: i32) {
    match PANEL_OPEN.get() {
        PN_START => start_activate(id),
        PN_QS => qs_activate(id),
        PN_WIFI => wifi_activate(id),
        PN_BATT => batt_activate(id),
        PN_CAL => cal_activate(id),
        _ => {}
    }
}

// Start is centered in the work area; other panels are above the icon that opened them. The content's bottom = the
// dock's top - PAN_GAP. Gives the window's (x, y, width, height).
fn panel_place(cw: i32, ch: i32) -> (i32, i32, i32, i32) {
    let anchor = PAN_ANCHOR.get();
    let bar = PAN_BAR.get();
    let from = PAN_EDGE_FROM.get();
    let down = from == 1;
    let pt = POINT { x: anchor, y: if down { bar + 1 } else { bar - 1 } };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(mon, &mut mi);
    }
    let wa = mi.rcWork;
    let m = pan_m();
    let edge = s(PAN_EDGE as f32);
    let gap = s(PAN_GAP as f32);
    let centered = PANEL_OPEN.get() == PN_START;
    let side = (from - 1).max(0);
    if side != 0 {
        // Next to a taskbar that stands: level with what was clicked, and always as a whole on the screen.
        let x = if side == 1 { wa.left + gap.min(edge) } else { wa.right - gap.min(edge) - cw };
        let y = (bar - ch / 2).min(wa.bottom - edge - ch).max(wa.top + edge);
        return (x - m, y - m, cw + 2 * m, ch + 2 * m);
    }
    if down {
        // The bar is at the top: the panel hangs below it. The work area begins where the bar ends.
        let r = place_panel_rect((wa.left, wa.top, wa.right, wa.bottom), anchor, wa.bottom, (cw, ch), centered, edge, gap, m);
        return (r.0, wa.top + gap.min(edge) - m, r.2, r.3);
    }
    place_panel_rect((wa.left, wa.top, wa.right, wa.bottom), anchor, bar, (cw, ch), centered, edge, gap, m)
}

/// Pure placement behind `panel_place`: `wa` is the work area (left, top, right, bottom), `anchor` the
/// trigger x, `bar` the taskbar top, `size` the content size. Returns the window rect (x, y, w, h).
#[allow(clippy::too_many_arguments)]
pub fn place_panel_rect(
    wa: (i32, i32, i32, i32),
    anchor: i32,
    bar: i32,
    size: (i32, i32),
    centered: bool,
    edge: i32,
    gap: i32,
    m: i32,
) -> (i32, i32, i32, i32) {
    let (cw, ch) = size;
    let (wl, wt, wr, _wb) = wa;
    let bottom = bar - gap;
    let mut x = if centered { (wl + wr - cw) / 2 } else { anchor - cw / 2 };
    if x < wl + edge {
        x = wl + edge;
    }
    if x + cw > wr - edge {
        x = wr - edge - cw;
    }
    let mut y = bottom - ch;
    if y < wt + edge {
        y = wt + edge;
    }
    (x - m, y - m, cw + 2 * m, ch + 2 * m)
}

/// How far the window is below its place, in pixels, while it rises.
static PAN_UP: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

fn pan_rise() -> i32 {
    ((1.0 - pan_ease()) * sf(PAN_RISE as f32)).round() as i32
}

/// One step of the opening: the finished picture is moved and faded by Windows. Drawing everything again for each step
/// took longer than a step lasts.
fn panel_slide(h: HWND) {
    let mut wr = RECT::default();
    let up = pan_rise();
    let bf = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: (255.0 * pan_ease()) as u8, AlphaFormat: AC_SRC_ALPHA as u8 };
    // SAFETY: our own layered window, which has its picture already.
    unsafe {
        if GetWindowRect(h, &mut wr).is_err() {
            return;
        }
        let to = POINT { x: wr.left, y: wr.top - PAN_UP.get() + up };
        if UpdateLayeredWindow(h, None, Some(&to), None, None, None, COLORREF(0), Some(&bf), ULW_ALPHA).is_ok() {
            PAN_UP.set(up);
            return;
        }
    }
    panel_render(h);
}

pub fn panel_render(h: HWND) {
    let begun = Instant::now();
    unsafe {
        let _ = RemovePropW(h, w!("w12p"));
    }
    if h.0.is_null() || PANEL_OPEN.get() < 0 {
        return;
    }
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    let mut wr = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut wr);
    }
    wr.top -= PAN_UP.get();
    wr.bottom -= PAN_UP.get();
    let ww = wr.right - wr.left;
    let wh = wr.bottom - wr.top;
    let m = pan_m();
    if ww <= 0 || wh <= 0 {
        return;
    }
    let cw = (ww - 2 * m) as f32;
    let ch = (wh - 2 * m) as f32;
    ensure_mem(ww, wh);
    let br = RECT { left: 0, top: 0, right: ww, bottom: wh };
    if unsafe { rt.BindDC(MEMDC.get(), &br) }.is_err() {
        return;
    }
    let fm = m as f32;
    let origin = Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: fm, M32: fm };
    let ident = Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 };
    PAN_N_HIT.set(0);
    let rad = sf(PAN_RADIUS as f32);
    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        rt.SetTransform(&origin);
    }
    // Live behind-window Acrylic glass: blurs the actual windows behind Start Menu / Quick Settings!
    crate::log::timed("glass", || mica_begin(h, &wr));
    pan_shadow(cw, ch, rad);
    let pal = *PALETTE.borrow();
    super::core_c2::surface_live(0.0, 0.0, cw, ch, rad, pal.panel);
    panel_content(cw, ch);
    unsafe {
        rt.SetTransform(&ident);
    }
    let hr = crate::log::timed("EndDraw", || unsafe { rt.EndDraw(None, None) });
    if let Err(e) = hr {
        if e.code() == D2DERR_RECREATE_TARGET {
            create_target();
            let _ = w12_invalidate(h, None, false);
            return;
        }
    }
    let up = pan_rise();
    let at = RECT { top: wr.top + up, bottom: wr.bottom + up, ..wr };
    PAN_UP.set(up);
    crate::log::timed("show", || layer_present(h, &at, (255.0 * pan_ease()) as u8));
    aether_core::uia::present(h, false, 0.0, 1.0, || panel_uia_items(fm));
    let ms = begun.elapsed().as_millis();
    if ms > 40 {
        log(&format!("panel {}: one picture took {ms} ms ({ww} x {wh}){}", PANEL_OPEN.get(), crate::log::slow_steps()));
    }
}

/// Exposes Start Menu, Quick Settings, and Calendar interactive hit regions to UI Automation.
/// Only evaluated when a screen reader / accessibility client has queried `WM_GETOBJECT`.
fn panel_uia_items(fm: f32) -> Vec<aether_core::uia::Item> {
    use aether_core::uia::{id_of, Item as UiaItem, Role};
    let kind = PANEL_OPEN.get();
    let n = PAN_N_HIT.get().max(0) as usize;
    let hits = PAN_HIT.borrow();
    let apps = APPS.borrow();
    let mut out = Vec::with_capacity(n);
    for (idx, h) in hits.iter().take(n).enumerate() {
        let area = [h.r.left + fm, h.r.top + fm, h.r.right + fm, h.r.bottom + fm];
        let (role, name): (Role, String) = if kind == PN_START {
            match h.id {
                PAN_ID_START_Q => (Role::Edit, "Search apps, files, and settings".into()),
                PAN_ID_START_Q_CLEAR => (Role::Button, "Clear search".into()),
                PAN_ID_START_GEAR => (Role::Button, "AetherRS Settings".into()),
                PAN_ID_START_USER => (Role::Button, "User profile".into()),
                PAN_ID_START_POWER => (Role::Button, "Power options".into()),
                PAN_ID_START_LOCK => (Role::Button, "Lock PC".into()),
                PAN_ID_START_SLEEP => (Role::Button, "Sleep".into()),
                PAN_ID_START_RESTART => (Role::Button, "Restart".into()),
                PAN_ID_START_OFF => (Role::Button, "Shut down".into()),
                PAN_ID_START_ALL_VIEW => (Role::Button, "All apps".into()),
                PAN_ID_START_HOME => (Role::Button, "Back to pinned".into()),
                PAN_ID_START_FILES => (Role::Button, "Files".into()),
                PAN_ID_START_PIN_EXPAND => (Role::Button, "Expand or collapse pinned apps".into()),
                PAN_ID_START_SIDE_COLLAPSE => (Role::Button, "Toggle side hub".into()),
                PAN_ID_START_FOOT_EXP => (Role::Button, "File Explorer".into()),
                PAN_ID_START_FOOT_DOCS => (Role::Button, "Documents".into()),
                PAN_ID_START_FOOT_DL => (Role::Button, "Downloads".into()),
                PAN_ID_START_FOOT_PIC => (Role::Button, "Pictures".into()),
                id if id >= PAN_ID_START_PIN && id < PAN_ID_START_PIN + MAXAPPS => {
                    let ai = (id - PAN_ID_START_PIN) as usize;
                    let nm = apps.get(ai).map(|a| a.name.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "Pinned app".into());
                    (Role::Button, nm)
                }
                id if id >= PAN_ID_START_ALL_APP && id < PAN_ID_START_ALL_APP + 4096 => {
                    (Role::Button, format!("App {}", id - PAN_ID_START_ALL_APP + 1))
                }
                _ => (Role::Button, format!("Start control {}", idx + 1)),
            }
        } else if kind == PN_QS {
            match h.id {
                PAN_ID_VOL_MUTE => (Role::Button, "Mute volume".into()),
                PAN_ID_VOL_TRACK => (Role::Button, "Volume slider".into()),
                PAN_ID_BRI_TRACK => (Role::Button, "Brightness slider".into()),
                PAN_ID_QS_SET => (Role::Button, "Open Settings".into()),
                PAN_ID_QS_EDIT => (Role::Button, "Edit Quick Settings".into()),
                _ => (Role::Button, format!("Quick Settings item {}", idx + 1)),
            }
        } else if kind == PN_CAL {
            match h.id {
                PAN_ID_CAL_PREV => (Role::Button, "Previous month".into()),
                PAN_ID_CAL_NEXT => (Role::Button, "Next month".into()),
                PAN_ID_CAL_TODAY => (Role::Button, "Today".into()),
                _ => (Role::Button, format!("Calendar item {}", idx + 1)),
            }
        } else {
            (Role::Button, format!("Panel item {}", idx + 1))
        };
        out.push(UiaItem::new(id_of(&("pan", kind, h.id, idx)), role, area).named(&name));
    }
    out
}

fn panel_tick() {
    let dur = aether_core::anim::scale_ms(PAN_ANIM_MS);
    let now = Instant::now();
    let t0 = PAN_T0.get().unwrap_or(now);
    let mut t = if dur <= 0.0 { 1.0 } else { now.duration_since(t0).as_secs_f32() * 1000.0 / dur };
    if t >= 1.0 {
        t = 1.0;
        aether_core::anim::beat_end(PAN.get(), 1);
        pan_boost_set(false);
    }
    PAN_T.set(t);
    panel_slide(PAN.get());
}

pub fn panel_close() {
    let was = PANEL_OPEN.get();
    if was < 0 {
        return;
    }
    let close_fullscreen_peek = was == PN_START && FULLSCREEN_START_PEEK.get();
    let restore_fullscreen_mica = close_fullscreen_peek && MICA_FULLSCREEN_SNAPSHOT.get();
    // first: ShowWindow(SW_HIDE) causes WM_ACTIVATE, which would call panel_close again
    PANEL_OPEN.set(-1);
    PAN_HOV.set(-1);
    PAN_DOWN.set(-1);
    PAN_DRAG.set(false);
    let pan = PAN.get();
    if !pan.0.is_null() {
        unsafe {
            if GetCapture() == pan {
                let _ = ReleaseCapture();
            }
            aether_core::anim::beat_end(pan, 1);
            let _ = ShowWindow(pan, SW_HIDE);
        }
    }
    pan_boost_set(false);
    pan_sub_anim_stop();
    if was == PN_START {
        FULLSCREEN_START_PEEK.set(false);
        kill_timer(T_NL);
        kill_timer(T_NL_ICON);
        nl_api_close();
        start_reset();
    }
    // release the WMI brightness connection: nothing keeps working while the panel is closed
    if was == PN_QS {
        super::qs_sub::close();
        qs_release();
    }
    if was == PN_CAL {
        super::calendar::cal_on_close();
    }
    if restore_fullscreen_mica {
        mica_restore_wallpaper();
    }
    // the shared DIB had grown to the panel's size; the next drawing makes one for the dock again
    release_mem();
    // the panel's memory pages are given back 3 seconds later
    trim_soon();
    if close_fullscreen_peek {
    }
    // the top pills come back when nothing covers them any more
    apply_pills(false);
}

pub fn panel_open(id: i32, anchor_x: i32, bar_top: i32) {
    super::desk_menu_ui::desk_menu_close();
    let mut pan = PAN.get();
    if pan.0.is_null() {
        let created = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("AetherRSShellPanel"),
                w!(""),
                WS_POPUP,
                0,
                0,
                10,
                10,
                None,
                None,
                Some(HI.get()),
                None,
            )
        };
        let Ok(hwnd) = created else { return };
        pan = hwnd;
        PAN.set(pan);
        // one of our layered windows (prop "w12l"): w12_invalidate sends WM_W12_RENDER, not a plain InvalidateRect.
        unsafe {
            let _ = SetPropW(pan, w!("w12l"), Some(HANDLE(1 as *mut std::ffi::c_void)));
        }
    }
    // has to come before apply_pills: TopBlocked reads PANEL_OPEN
    PANEL_OPEN.set(id);
    PAN_ANCHOR.set(anchor_x);
    PAN_BAR.set(bar_top);
    PAN_EDGE_FROM.set(super::core_c2::OPEN_FROM.take().unwrap_or_else(super::core_c2::main_edge));
    PAN_HOV.set(-1);
    PAN_DOWN.set(-1);
    PAN_DRAG.set(false);
    PAN_TRACK.set(false);
    PAN_UP.set(0);
    QS_SCROLL.set(0);
    if aether_core::anim::is_enabled() {
        PAN_T.set(0.0);
        PAN_T0.set(Some(Instant::now()));
    } else {
        PAN_T.set(1.0);
        PAN_T0.set(None);
    }
    let mut cw = 0;
    let mut ch = 0;
    panel_measure(id, &mut cw, &mut ch);
    if id == PN_START {
        set_timer(T_NL, 10000);
        set_timer(T_NL_ICON, 300);
    }
    let (wx, wy, ww, wh) = panel_place(cw, ch);
    // Capture the real live windows behind the panel right before it becomes visible!
    super::core_c2::live_glass_capture(true);
    unsafe {
        let _ = SetWindowPos(pan, Some(HWND_TOPMOST), wx, wy, ww, wh, SWP_NOACTIVATE);
    }
    panel_render(pan);
    unsafe {
        let _ = ShowWindow(pan, if id == PN_START { SW_SHOW } else { SW_SHOWNOACTIVATE });
        // Guarantee Start and shell panels reliably claim keyboard focus (even when opened from a
        // WS_EX_NOACTIVATE taskbar click or while another app holds foreground lock).
        let _ = BringWindowToTop(pan);
        let _ = SetForegroundWindow(pan);
        if GetForegroundWindow() != pan {
            let fg = GetForegroundWindow();
            let ft = if fg.0.is_null() { 0 } else { GetWindowThreadProcessId(fg, None) };
            let me = GetCurrentThreadId();
            if ft != 0 && ft != me && AttachThreadInput(me, ft, true).as_bool() {
                let _ = BringWindowToTop(pan);
                let _ = SetForegroundWindow(pan);
                let _ = SetActiveWindow(pan);
                let _ = AttachThreadInput(me, ft, false);
            }
        }
        // Final fallback when foreground lock / UIPI blocks AttachThreadInput (e.g. elevated app focused):
        // a harmless synthetic Alt key-up satisfies Windows's foreground-change rule so Start Search accepts typing.
        if GetForegroundWindow() != pan {
            keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, 0);
            let _ = BringWindowToTop(pan);
            let _ = SetForegroundWindow(pan);
        }
        let _ = SetFocus(Some(pan));
        if aether_core::anim::is_enabled() {
            pan_boost_set(true);
            aether_core::anim::beat(pan, 1);
        }
    }
    // a panel is open: the top pills are hidden (TopBlocked)
    apply_pills(false);
}

/// Re-measure and smoothly reposition the currently open panel (e.g., when a notification expands wider).
pub fn panel_resize_current() {
    let id = PANEL_OPEN.get();
    let pan = PAN.get();
    if id < 0 || pan.0.is_null() {
        return;
    }
    let mut cw = 0;
    let mut ch = 0;
    panel_measure(id, &mut cw, &mut ch);
    let (wx, wy, ww, wh) = panel_place(cw, ch);
    PAN_UP.set(0);
    unsafe {
        let _ = SetWindowPos(pan, Some(HWND_TOPMOST), wx, wy, ww, wh, SWP_NOACTIVATE);
    }
    panel_render(pan);
}

pub fn panel_toggle(id: i32, anchor_x: i32, bar_top: i32) {
    super::desk_menu_ui::desk_menu_close();
    if PANEL_OPEN.get() == id {
        panel_close();
        return;
    }
    // the old tray flyout doesn't show together with a panel
    crate::features::tray::close_flyout();
    // close another open panel first: a pill doesn't activate its window, so there is no WM_ACTIVATE
    panel_close();
    panel_open(id, anchor_x, bar_top);
}

// Actions that close the panel and then open something else (Settings, a program, a shortcut).
pub fn pan_uri(uri: &str) {
    panel_close();
    // shell mode: Store apps and Settings without Explorer when possible
    shell_open(uri);
}

pub fn pan_keys(k1: u16, k2: u16, k3: u16) {
    panel_close();
    send_keys(k1, k2, k3);
}

// Start Menu drag-edge resize state (Part D: resizable width & height persisted in [shell] startW/startH).
// Edge bitmask: 1=left, 2=right, 4=top, 8=bottom.
static PAN_RESIZE_MASK: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(0));
static PAN_RESIZE_PT0: SyncCell<Cell<POINT>> = SyncCell::new(Cell::new(POINT { x: 0, y: 0 }));
static PAN_RESIZE_SZ0: SyncCell<Cell<(i32, i32)>> = SyncCell::new(Cell::new((0, 0)));

fn start_edge_mask(h: HWND, x: i32, y: i32) -> u8 {
    if PANEL_OPEN.get() != PN_START {
        return 0;
    }
    let mut rc = RECT::default();
    if unsafe { GetClientRect(h, &mut rc) }.is_err() {
        return 0;
    }
    let m = pan_m();
    let l = m;
    let t = m;
    let r = rc.right - m;
    let b = rc.bottom - m;
    let grip = s(9.0).max(7);
    let mut mask = 0u8;
    if y >= t - 4 && y <= b + 4 {
        if (x - l).abs() <= grip { mask |= 1; }
        if (x - r).abs() <= grip { mask |= 2; }
    }
    if x >= l - 4 && x <= r + 4 {
        if (y - t).abs() <= grip { mask |= 4; }
        if (y - b).abs() <= grip { mask |= 8; }
    }
    mask
}

fn start_resize_apply(h: HWND) {
    let mask = PAN_RESIZE_MASK.get();
    if mask == 0 || PANEL_OPEN.get() != PN_START {
        return;
    }
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_err() {
        return;
    }
    let p0 = PAN_RESIZE_PT0.get();
    let (w0, h0) = PAN_RESIZE_SZ0.get();
    let dx = pt.x - p0.x;
    let dy = pt.y - p0.y;
    let work = super::monitors::target_monitor().work;
    let max_w = ((work.right - work.left) - s(32.0)).clamp(s(560.0), s(1120.0));
    let max_h = ((work.bottom - work.top) - s(32.0)).clamp(s(480.0), s(900.0));
    let mut nw = w0;
    let mut nh = h0;
    // Start Menu is centered horizontally, so dragging left/right expands symmetrically by 2*dx.
    if mask & 2 != 0 { nw = w0 + dx * 2; }
    if mask & 1 != 0 { nw = w0 - dx * 2; }
    if mask & 4 != 0 { nh = h0 - dy; }
    if mask & 8 != 0 { nh = h0 + dy; }
    nw = nw.clamp(s(560.0), max_w);
    nh = nh.clamp(s(480.0), max_h);
    let (wx, wy, ww, wh) = panel_place(nw, nh);
    PAN_UP.set(0);
    unsafe {
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), wx, wy, ww, wh, SWP_NOACTIVATE);
    }
    panel_render(h);
}

pub fn panel_drag(x: i32) {
    if PANEL_OPEN.get() == PN_QS {
        qs_drag((x - pan_m()) as f32);
    }
}

// lParam/wParam are taken apart by hand (signed LOWORD/HIWORD).
fn lp_x(lp: LPARAM) -> i32 {
    (lp.0 & 0xFFFF) as u16 as i16 as i32
}

fn lp_y(lp: LPARAM) -> i32 {
    ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32
}

fn wheel_delta(wp: WPARAM) -> i32 {
    ((wp.0 >> 16) & 0xFFFF) as u16 as i16 as i32
}

pub unsafe extern "system" fn panel_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_WINDOWPOSCHANGED {
        // it moved: the glass shows another part of the wallpaper
        mica_moved(h, lp);
    }
    if START_CONTEXT_MENU_OPEN.get() {
        let mut context_result = LRESULT(0);
        if start_context_menu_message(h, m, wp, lp, &mut context_result) {
            return context_result;
        }
    }
    match m {
        WM_NCHITTEST => return LRESULT(HTCLIENT as isize),
        WM_NCACTIVATE => return DefWindowProcW(h, m, WPARAM(1), lp),
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            BeginPaint(h, &mut ps);
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_W12_RENDER => {
            // Coalesce any queued rapid WM_CHAR / WM_MOUSEWHEEL messages for Start Menu BEFORE rendering
            // so fast typing or fast wheel flicks never build a frame backlog behind UpdateLayeredWindow.
            if PANEL_OPEN.get() == PN_START {
                let mut qm = MSG::default();
                let mut drained = 0u32;
                while drained < 24 && PeekMessageW(&mut qm, Some(h), WM_CHAR, WM_CHAR, PM_REMOVE).as_bool() {
                    start_char(qm.wParam.0 as u16);
                    drained += 1;
                }
                let mut wdelta = 0i32;
                let mut wcount = 0u32;
                while wcount < 16 && PeekMessageW(&mut qm, Some(h), WM_MOUSEWHEEL, WM_MOUSEWHEEL, PM_REMOVE).as_bool() {
                    wdelta = wdelta.saturating_add(wheel_delta(qm.wParam));
                    wcount += 1;
                }
                if wdelta != 0 {
                    start_wheel(wdelta);
                }
            }
            panel_render(h);
            return LRESULT(0);
        }
        WM_TIMER => {
            match wp.0 {
                1 => panel_tick(),
                // a Quick Settings tile held for 0.5 seconds: open its settings; releasing the button doesn't switch
                // it
                2 => {
                    let _ = KillTimer(Some(h), 2);
                    if PANEL_OPEN.get() == PN_QS && qs_is_tile(PAN_DOWN.get()) {
                        let id = PAN_DOWN.get();
                        PAN_DOWN.set(-1);
                        qs_tile_hold(id); // closes the panel
                    }
                }
                3 => {
                    let keep_sub = super::qs_sub::tick();
                    let keep_qs = super::qs::qs_scroll_tick();
                    if keep_sub || keep_qs {
                        panel_render(h);
                    } else {
                        pan_sub_anim_stop();
                    }
                }
                88 => {
                    let _ = KillTimer(Some(h), 88);
                    w12_invalidate(h, None, false);
                }
                _ => {}
            }
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            // a click outside closes it
            if (wp.0 & 0xFFFF) == WA_INACTIVE as usize && !START_CONTEXT_MENU_OPEN.get() {
                panel_close();
            }
            return LRESULT(0);
        }
        WM_CONTEXTMENU => {
            if PANEL_OPEN.get() == PN_START {
                start_context_menu(h, lp_x(lp), lp_y(lp));
                return LRESULT(0);
            }
        }
        WM_KEYDOWN => {
            let key = wp.0 as u16;
            let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
            if PANEL_OPEN.get() == PN_START && (key == VK_APPS.0 || (key == VK_F10.0 && shift)) {
                start_context_menu(h, -1, -1);
                return LRESULT(0);
            }
            if PANEL_OPEN.get() == PN_START && start_key(wp.0 as i32) {
                w12_invalidate(h, None, false);
            } else if PANEL_OPEN.get() == PN_QS && super::qs_sub::on_key(key) {
                w12_invalidate(h, None, false);
            } else if key == VK_ESCAPE.0 {
                panel_close();
            }
            return LRESULT(0);
        }
        WM_CHAR => {
            if PANEL_OPEN.get() == PN_START {
                start_char(wp.0 as u16);
                w12_invalidate(h, None, false);
            } else if PANEL_OPEN.get() == PN_QS && super::qs_sub::on_char(wp.0 as u16) {
                w12_invalidate(h, None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            if !PAN_TRACK.get() {
                let mut t = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut t);
                PAN_TRACK.set(true);
            }
            let x = lp_x(lp);
            let y = lp_y(lp);
            if PAN_RESIZE_MASK.get() != 0 {
                start_resize_apply(h);
                return LRESULT(0);
            }
            if PAN_DRAG.get() {
                panel_drag(x);
            }
            let hit = pan_hit_at(x, y);
            if PANEL_OPEN.get() == PN_START && super::start_draw::start_pin_drag_move(x, y, hit) {
                w12_invalidate(h, None, false);
                return LRESULT(0);
            }
            if hit != PAN_HOV.get() {
                PAN_HOV.set(hit);
                w12_invalidate(h, None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            PAN_TRACK.set(false);
            if PAN_HOV.get() != -1 {
                PAN_HOV.set(-1);
                w12_invalidate(h, None, false);
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            // Ensure clicking anywhere inside Start / Quick Settings (especially the search box)
            // reclaims keyboard focus if Windows previously withheld foreground activation.
            if GetForegroundWindow() != h {
                let _ = SetForegroundWindow(h);
            }
            let _ = SetFocus(Some(h));
            let x = lp_x(lp);
            let y = lp_y(lp);
            let rmask = start_edge_mask(h, x, y);
            if rmask != 0 {
                let mut pt = POINT::default();
                let mut rc = RECT::default();
                if GetCursorPos(&mut pt).is_ok() && GetClientRect(h, &mut rc).is_ok() {
                    let m2 = pan_m() * 2;
                    PAN_RESIZE_MASK.set(rmask);
                    PAN_RESIZE_PT0.set(pt);
                    PAN_RESIZE_SZ0.set(((rc.right - rc.left - m2).max(s(560.0)), (rc.bottom - rc.top - m2).max(s(480.0))));
                    SetCapture(h);
                    return LRESULT(0);
                }
            }
            PAN_DOWN.set(pan_hit_at(x, y));
            let down = PAN_DOWN.get();
            if PANEL_OPEN.get() == PN_START
                && down >= PAN_ID_START_PIN
                && down < PAN_ID_START_PIN + MAXAPPS
            {
                super::start_draw::start_pin_drag_down(down - PAN_ID_START_PIN, x, y);
                SetCapture(h);
            }
            if down == PAN_ID_VOL_TRACK
                || down == PAN_ID_BRI_TRACK
                || super::qs_sub::is_drag_id(down)
            {
                PAN_DRAG.set(true);
                SetCapture(h);
                panel_drag(x);
            }
            if PANEL_OPEN.get() == PN_QS && qs_is_tile(down) {
                // ~350ms hold opens Quick Settings sub-page in-place (Part F1).
                SetTimer(Some(h), 2, 350, None);
            }
            w12_invalidate(h, None, false);
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let x = lp_x(lp);
            let y = lp_y(lp);
            if PAN_RESIZE_MASK.get() != 0 {
                PAN_RESIZE_MASK.set(0);
                let _ = ReleaseCapture();
                let mut rc = RECT::default();
                if GetClientRect(h, &mut rc).is_ok() {
                    let m2 = pan_m() * 2;
                    let scale = sf(1.0).max(0.5);
                    let w_dip = (((rc.right - rc.left - m2) as f32) / scale).round() as i32;
                    let h_dip = (((rc.bottom - rc.top - m2) as f32) / scale).round() as i32;
                    let _ = ini_write("shell", "startW", &w_dip.clamp(560, 1120).to_string());
                    let _ = ini_write("shell", "startH", &h_dip.clamp(480, 900).to_string());
                }
                return LRESULT(0);
            }
            // released within 0.35 seconds: a normal tap
            let _ = KillTimer(Some(h), 2);
            if PAN_DRAG.get() {
                PAN_DRAG.set(false);
                let _ = ReleaseCapture();
                if PANEL_OPEN.get() == PN_QS {
                    qs_drag_end();
                }
            }
            let hit = pan_hit_at(x, y);
            let down = PAN_DOWN.get();
            PAN_DOWN.set(-1);
            if PANEL_OPEN.get() == PN_START && super::start_draw::start_pin_drag_active() {
                let _ = ReleaseCapture();
                if super::start_draw::start_pin_drag_up(hit) {
                    w12_invalidate(h, None, false);
                    return LRESULT(0);
                }
            }
            if hit >= 0 && hit == down {
                panel_activate(hit); // may close the panel
            }
            if PANEL_OPEN.get() >= 0 {
                w12_invalidate(h, None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = wheel_delta(wp);
            match PANEL_OPEN.get() {
                PN_QS => {
                    if super::qs_sub::on_wheel(delta) {
                        w12_invalidate(h, None, false);
                    } else {
                        // screen coordinates become client coordinates
                        let mut pt = POINT { x: lp_x(lp), y: lp_y(lp) };
                        let _ = ScreenToClient(h, &mut pt);
                        // above a slider: change its value; otherwise scroll the tiles
                        qs_wheel(delta, pt.y - pan_m());
                        w12_invalidate(h, None, false);
                    }
                }
                PN_WIFI => {
                    // scroll the list of networks
                    wifi_wheel(delta);
                    w12_invalidate(h, None, false);
                }
                PN_START => {
                    start_wheel(delta);
                }
                PN_CAL => {
                    super::calendar::cal_wheel(delta);
                    w12_invalidate(h, None, false);
                }
                _ => {}
            }
            return LRESULT(0);
        }
        WM_W12_BRI => {
            qs_bri_notify(wp, lp);
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            if PANEL_OPEN.get() == PN_START {
                let mut pt = POINT::default();
                if GetCursorPos(&mut pt).is_ok() && ScreenToClient(h, &mut pt).as_bool() {
                    let mask = if PAN_RESIZE_MASK.get() != 0 { PAN_RESIZE_MASK.get() } else { start_edge_mask(h, pt.x, pt.y) };
                    if mask != 0 {
                        let cid = match mask {
                            1 | 2 => IDC_SIZEWE,
                            4 | 8 => IDC_SIZENS,
                            5 | 10 => IDC_SIZENWSE,
                            _ => IDC_SIZENESW,
                        };
                        if let Ok(cur) = LoadCursorW(None, cid) {
                            let _ = SetCursor(Some(cur));
                            return LRESULT(1);
                        }
                    }
                }
            }
            if (lp.0 & 0xFFFF) == HTCLIENT as isize && PAN_HOV.get() >= 0 {
                if let Ok(cur) = LoadCursorW(None, IDC_HAND) {
                    let _ = SetCursor(Some(cur));
                }
                return LRESULT(1);
            }
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}
