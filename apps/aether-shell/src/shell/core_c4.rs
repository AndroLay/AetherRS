//! Window events, the minimize animation, dragging icons, and the window procedure of the pills.
use super::prelude::*;
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
    DWMWA_CLOAKED, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION,
    DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_LBUTTON};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;

// ---------------------------------------------------------------- finding a dock icon

/// Fills `r` with the screen box of the dock icon of window `w`.
pub fn dock_icon_rect(w: HWND, r: &mut RECT) -> bool {
    let n = NITEMS.get().max(0) as usize;
    let items = ITEMS.borrow();
    let pills = PILLS.borrow();
    let apps = APPS.borrow();
    for it in items.iter().take(n) {
        if it.ty != IT_APP || it.pill < 0 || it.pill >= NBOTTOM {
            continue;
        }
        let Some(p) = pills.get(it.pill as usize).copied() else {
            continue;
        };
        if !p.shown {
            continue;
        }
        let Some(a) = apps.get(it.app as usize) else {
            continue;
        };
        if a.wins.contains(&w) {
            *r = crate::features::bar_place::item_rect(it, &p);
            return true;
        }
    }
    false
}

/// The animation's window is transparent and never active.
pub unsafe extern "system" fn anim_wnd_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_NCHITTEST {
        return LRESULT(HTTRANSPARENT as isize);
    }
    if m == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

static MIN_ANIM_BOOST: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static BASE_ANIM_BOOST: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

fn min_boost_set(on: bool) {
    let was = MIN_ANIM_BOOST.get();
    if on && !was {
        MIN_ANIM_BOOST.set(true);
        aether_core::anim::boost_begin();
    } else if !on && was {
        MIN_ANIM_BOOST.set(false);
        aether_core::anim::boost_end();
    }
}

fn base_boost_set(on: bool) {
    let was = BASE_ANIM_BOOST.get();
    if on && !was {
        BASE_ANIM_BOOST.set(true);
        aether_core::anim::boost_begin();
    } else if !on && was {
        BASE_ANIM_BOOST.set(false);
        aether_core::anim::boost_end();
    }
}

/// Ends the minimize animation.
pub fn min_anim_stop() {
    aether_core::anim::beat_end(MSG.get(), T_MINANIM as usize);
    min_boost_set(false);
    let thumb = ANIM_THUMB.get();
    if thumb != 0 {
        let _ = unsafe { DwmUnregisterThumbnail(thumb) };
        ANIM_THUMB.set(0);
    }
    let aw = ANIM_WND.get();
    if !aw.0.is_null() {
        let _ = unsafe { ShowWindow(aw, SW_HIDE) };
    }
}

/// One step of the animation: the thumbnail shrinks from the window to the dock icon.
pub fn min_anim_step() {
    if ANIM_THUMB.get() == 0 {
        min_anim_stop();
        return;
    }
    // The difference wraps around, as tick counts do.
    let elapsed = unsafe { GetTickCount64() }.saturating_sub(ANIM_START.get()) as f32;
    let t = elapsed / 300.0;
    if t >= 1.0 {
        min_anim_stop();
        return;
    }
    // Speeds up like the "scale" effect of macOS.
    let e = t * t * (1.6 - 0.6 * t);
    let from = ANIM_FROM.get();
    let to = ANIM_TO.get();
    let mix = |a: i32, b: i32| a + ((b - a) as f32 * e) as i32;
    let rect = RECT {
        left: mix(from.left, to.left),
        top: mix(from.top, to.top),
        right: mix(from.right, to.right),
        bottom: mix(from.bottom, to.bottom),
    };
    let props = DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY | DWM_TNP_VISIBLE | DWM_TNP_SOURCECLIENTAREAONLY,
        rcDestination: rect,
        opacity: (255.0 * if t < 0.75 { 1.0 } else { (1.0 - t) / 0.25 }) as u8,
        fVisible: BOOL(1),
        fSourceClientAreaOnly: BOOL(0),
        ..unsafe { std::mem::zeroed() }
    };
    let _ = unsafe { DwmUpdateThumbnailProperties(ANIM_THUMB.get(), &props) };
}

/// The dock and top pills stay above the animated thumbnail. The handles are copied first, so that `PILLS` isn't
/// borrowed while `SetWindowPos` sends messages.
fn raise_pills() {
    let targets: Vec<HWND> = {
        let pills = PILLS.borrow();
        pills
            .iter()
            .enumerate()
            .take(MAXPILLS as usize)
            .filter(|(i, p)| !p.h.0.is_null() && !crate::features::bar_place::desk_layer(*i as i32))
            .map(|(_, p)| p.h)
            .collect()
    };
    for h in targets {
        let _ = unsafe {
            SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)
        };
    }
}

// ---------------------------------------------------------------- adaptive background

/// A maximized window that is visible, not cloaked, and on the main screen.
pub(crate) fn zoomed_on_primary(w: HWND) -> bool {
    if w.0.is_null() {
        return false;
    }
    unsafe {
        if !IsWindowVisible(w).as_bool() || IsIconic(w).as_bool() || !IsZoomed(w).as_bool() {
            return false;
        }
        let mut cloaked: u32 = 0;
        if DwmGetWindowAttribute(
            w,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut std::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
        {
            return false; // another virtual desktop
        }
        let tmon = super::monitors::target_monitor().monitor;
        let center = POINT { x: (tmon.left + tmon.right) / 2, y: (tmon.top + tmon.bottom) / 2 };
        MonitorFromWindow(w, MONITOR_DEFAULTTONULL) == MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST)
    }
}

// ---------------------------------------------------------------- minimize animation

/// The last `GetTickCount64` of `min_anim_start`.
static MIN_ANIM_LAST_TICK: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));

/// Starts the animation of a minimized window towards its dock icon.
pub fn min_anim_start(w: HWND) {
    if !aether_core::anim::is_enabled() {
        return;
    }
    let aw = ANIM_WND.get();
    if aw.0.is_null() || FULLSCREEN.get() {
        return;
    }
    // Win+D / Win+M minimize many windows at once; their animations would cover each other. Skipped during a series
    // of minimizes (400 ms) or while Win + D/M is held.
    let now = unsafe { GetTickCount64() };
    let burst = now.saturating_sub(MIN_ANIM_LAST_TICK.get()) < 400;
    MIN_ANIM_LAST_TICK.set(now);
    // GetAsyncKeyState: the high bit (down) is a negative i16.
    let key_down = |vk: i32| unsafe { GetAsyncKeyState(vk) } < 0;
    let win_held = key_down(VK_LWIN.0 as i32) || key_down(VK_RWIN.0 as i32);
    let dm_held = key_down(b'D' as i32) || key_down(b'M' as i32);
    if burst || (win_held && dm_held) {
        return;
    }
    let mut icon = RECT::default();
    if !dock_icon_rect(w, &mut icon) {
        return;
    }
    let mut wpl: WINDOWPLACEMENT = unsafe { std::mem::zeroed() };
    wpl.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
    if unsafe { GetWindowPlacement(w, &mut wpl) }.is_err() {
        return;
    }
    let mut from = wpl.rcNormalPosition;
    if (wpl.flags.0 & WPF_RESTORETOMAXIMIZED.0) != 0 {
        let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        let mon = unsafe { MonitorFromWindow(w, MONITOR_DEFAULTTOPRIMARY) };
        if unsafe { GetMonitorInfoW(mon, &mut mi) }.as_bool() {
            from = mi.rcWork;
        }
    }
    let fw = from.right - from.left;
    let fh = from.bottom - from.top;
    if fw <= 0 || fh <= 0 {
        return;
    }
    min_anim_stop();
    let thumb = match unsafe { DwmRegisterThumbnail(aw, w) } {
        Ok(t) => t,
        Err(_) => return, // the thumbnail stays zero (reset by min_anim_stop)
    };
    ANIM_THUMB.set(thumb);
    let tw = icon_size() as f32 * 1.4; // the end: as large as the icon, with the window's proportions
    let thh = tw * fh as f32 / fw as f32;
    let cx = (icon.left + icon.right) as f32 / 2.0;
    let cy = (icon.top + icon.bottom) as f32 / 2.0;
    ANIM_FROM.set(from);
    ANIM_TO.set(RECT {
        left: (cx - tw / 2.0) as i32,
        right: (cx + tw / 2.0) as i32,
        top: (cy - thh / 2.0) as i32,
        bottom: (cy + thh / 2.0) as i32,
    });
    ANIM_START.set(unsafe { GetTickCount64() });
    let sw = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let sh = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let _ = unsafe {
        SetWindowPos(aw, Some(HWND_TOPMOST), 0, 0, sw, sh, SWP_NOACTIVATE | SWP_SHOWWINDOW)
    };
    raise_pills(); // the dock stays above the thumbnail: raise the pills again
    min_anim_step();
    min_boost_set(true);
    aether_core::anim::beat(MSG.get(), T_MINANIM as usize);
}

// ---------------------------------------------------------------- program windows

/// Command line of process `pid` (re-exported from `aether_core::proc`).
pub use aether_core::proc::process_cmdline;

/// The DPI changed: make formats, icons, layout and app bar position again.
pub fn on_dpi(dpi: i32) {
    if dpi <= 0 || dpi == DPI.get() {
        return;
    }
    DPI.set(dpi);
    create_formats();
    reload_icons();
    menu_icons();
    relayout();
    app_bar_set_pos_force();
    super::notch::notch_ensure();
}

/// the item in pill `pi` at client x, or -1.
pub fn hit_item(pi: i32, x: i32) -> i32 {
    let xf = x as f32;
    // Also for the magnified dock: the point under the pointer stays where it is (`dock_wave`).
    let n = NITEMS.get().max(0) as usize;
    let items = ITEMS.borrow();
    for (i, it) in items.iter().enumerate().take(n) {
        if it.pill == pi && xf >= it.x && xf < it.x + it.w {
            return i as i32;
        }
    }
    -1
}

/// loads the glass again when the wallpaper file changed.
pub fn mica_reload_wallpaper_if_changed(force: bool, repaint: bool) -> bool {
    if MICA_FULLSCREEN_SNAPSHOT.get() {
        return false;
    }
    let path = mica_resolve_wallpaper_path();
    let (size, write) = mica_wallpaper_stamp(&path);
    let same_path = path.as_str() == MICA_PATH.borrow().as_str();
    if !force && same_path && size == MICA_FILE_SIZE.get() && write == MICA_FILE_WRITE.get() {
        return false;
    }
    if !super::core_c2::mica_ahead(super::state::WM_W12_GLASS) {
        return false; // comes back with WM_W12_GLASS
    }
    GLASS_OK.set(crate::log::timed("glass", mica_load));
    apply_wallpaper_surface_tint();
    if repaint {
        invalidate_pills(true, true);
        notch_invalidate();
        let pan = PAN.get();
        if PANEL_OPEN.get() >= 0 && !pan.0.is_null() {
            let _ = w12_invalidate(pan, None, false);
        }
    }
    true
}

// ---------------------------------------------------------------- dragging icons

/// ends dragging a program's icon. When the order changed: move it in `APPS`, save, arrange again.
pub fn finish_drag() {
    let from = DRAG_FROM.get();
    let to = DRAG_TO.get();
    let nslots = NSLOTS.get();
    let slots = SLOTS.get();
    // The app in slot `s` (`SLOTS` -> `ITEMS`). -1 out of range.
    let slot_app = |s: i32| -> i32 {
        if s < 0 || s >= nslots {
            return -1;
        }
        ITEMS.borrow().get(slots[s as usize] as usize).map_or(-1, |it| it.app)
    };
    if from < 0 || to < 0 || from == to || from >= nslots || to >= nslots {
        // Back in its place: the icon's size still goes back smoothly.
        if from >= 0 && from < nslots {
            SETTLE_APP.set(slot_app(from));
            SETTLE_K.set(1.0);
        }
        start_anim();
        return;
    }
    let a = slot_app(from);
    let b = slot_app(to);
    let napps_len = APPS.borrow().len() as i32;
    if a < 0 || b < 0 || a >= napps_len || b >= napps_len || a >= MAXAPPS || b >= MAXAPPS {
        // An invalid index: don't move anything.
        SETTLE_APP.set(a);
        SETTLE_K.set(1.0);
        start_anim();
        return;
    }
    // Where the items are drawn before the order changes (the held icon is at the pointer).
    let mut drawn = vec![0.0f32; MAXAPPS as usize];
    let mut seen = vec![false; MAXAPPS as usize];
    {
        let items = ITEMS.borrow();
        let n = NITEMS.get().max(0) as usize;
        for it in items.iter().take(n) {
            if it.ty == IT_APP && it.app >= 0 && it.app < MAXAPPS {
                drawn[it.app as usize] = it.dx;
                seen[it.app as usize] = true;
            }
        }
    }
    // Take out element `a`, insert it at `b`.
    {
        let mut apps = APPS.borrow_mut();
        let tmp = apps.remove(a as usize);
        apps.insert(b as usize, tmp);
    }
    save_apps();
    relayout(); // every item is in its new slot at once; the drawn positions are put back below, so that they glide
    {
        let mut items = ITEMS.borrow_mut();
        let n = NITEMS.get().max(0) as usize;
        for it in items.iter_mut().take(n) {
            if it.ty != IT_APP {
                continue;
            }
            let nn = it.app; // this program's new index
            let mut o = nn; // its old index (the reverse of the move above)
            if nn == b {
                o = a;
            } else if a < b && nn >= a && nn < b {
                o = nn + 1;
            } else if a > b && nn > b && nn <= a {
                o = nn - 1;
            }
            if o >= 0 && o < MAXAPPS && seen[o as usize] {
                it.dx = drawn[o as usize];
            }
        }
    }
    SETTLE_APP.set(b); // the dropped icon starts at the size it was dragged with
    SETTLE_K.set(1.0);
    start_anim();
}

// ---------------------------------------------------------------- pills

// GET_X_LPARAM / GET_Y_LPARAM: the crate doesn't have these macros.
fn lp_x(lp: LPARAM) -> i32 {
    (lp.0 & 0xFFFF) as u16 as i16 as i32
}

fn lp_y(lp: LPARAM) -> i32 {
    ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32
}

// GET_WHEEL_DELTA_WPARAM: the signed wheel delta from HIWORD(wp).
fn wp_hi_signed(wp: WPARAM) -> i32 {
    ((wp.0 >> 16) & 0xFFFF) as u16 as i16 as i32
}

// Left/top inclusive, right/bottom exclusive.
fn point_in_rect(pt: POINT, rc: &RECT) -> bool {
    pt.x >= rc.left && pt.x < rc.right && pt.y >= rc.top && pt.y < rc.bottom
}

/// window procedure of the pills (dock, top pills, widgets). `GWLP_USERDATA` = the pill's index.
pub unsafe extern "system" fn pill_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_WINDOWPOSCHANGED {
        mica_moved(h, lp); // a widget was moved: its glass shows another part of the wallpaper
    }
    let mut pi = GetWindowLongPtrW(h, GWLP_USERDATA) as i32;
    if pi < 0 || pi >= MAXPILLS {
        pi = 0;
    }
    match m {
        WM_NCCALCSIZE => {
            if wp.0 != 0 {
                return LRESULT(0);
            }
        }
        WM_NCHITTEST => return LRESULT(HTCLIENT as isize),
        WM_WINDOWPOSCHANGING | WM_WINDOWPOSCHANGED | WM_SHOWWINDOW => super::widgets::stage_watch(m, lp),
        WM_NCACTIVATE => return DefWindowProcW(h, m, WPARAM(1), lp), // the acrylic material stays "active"
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_GETMINMAXINFO => {
            let mm = lp.0 as *mut MINMAXINFO;
            (*mm).ptMinTrackSize.x = 1;
            (*mm).ptMinTrackSize.y = 1;
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            // layered window: drawn through WM_W12_RENDER
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            BeginPaint(h, &mut ps);
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_W12_RENDER => {
            render_pill(h, pi);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            if (pi == 0 && crate::features::bar_place::dock_look())
                || (pi < NBOTTOM && (MODE.get() == MODE_SEGMENTED || super::state::BAR_ZOOM.get() > 0))
            {
                // Track live cursor coordinate along the taskbar for rim shine & macOS wave magnification.
                let nx = crate::features::bar_place::along(pi, lp_x(lp), lp_y(lp)) as f32;
                let hx = DOCK_HX.get();
                let hp = super::state::DOCK_HPILL.get();
                if hp != pi || hx < 0.0 || (nx - hx).abs() > sf(1.0) {
                    super::state::DOCK_HPILL.set(pi);
                    DOCK_HX.set(nx);
                    if super::state::BAR_ZOOM.get() == 2 {
                        start_anim();
                    }
                    let _ = w12_invalidate(h, None, false);
                }
            }
            let mut tr = TRACKING.get();
            // On the picture of the desktop the stage says when the mouse leaves.
            if !tr[pi as usize] && !super::widgets::stage_on() {
                let mut t: TRACKMOUSEEVENT = std::mem::zeroed();
                t.cbSize = std::mem::size_of::<TRACKMOUSEEVENT>() as u32;
                t.dwFlags = TME_LEAVE;
                t.hwndTrack = h;
                let _ = TrackMouseEvent(&mut t);
                tr[pi as usize] = true;
                TRACKING.set(tr);
            }
            if crate::features::bar_place::wg_idx(pi) >= 0 {
                // widget: hover (its size handle appears), move, or resize
                if WG_HOVER.get() != pi {
                    WG_HOVER.set(pi);
                    let _ = w12_invalidate(h, None, false);
                }
                if wp.0 & (MK_LBUTTON.0 as usize) != 0 {
                    wg_drag(pi);
                }
                return LRESULT(0);
            }
            if DRAG_CAND.get() && (wp.0 & (MK_LBUTTON.0 as usize)) != 0 && DRAG_PILL.get() == pi {
                // dragging a program
                let mx = crate::features::bar_place::along(pi, lp_x(lp), lp_y(lp));
                if !DRAG_ON.get() && (mx - DRAG_DOWN_X.get()).abs() > s(6.0) {
                    DRAG_ON.set(true);
                    HOT.set(-1);
                    tip_hide();
                }
                if DRAG_ON.get() {
                    DRAG_X.set(mx);
                    let nslots = NSLOTS.get().clamp(0, MAXITEMS);
                    let slots = SLOTS.get();
                    let mut best = 1e9f32;
                    {
                        let items = ITEMS.borrow();
                        for si in 0..nslots {
                            if let Some(it) = items.get(slots[si as usize] as usize) {
                                let d = (it.x + it.w / 2.0 - mx as f32).abs();
                                if d < best {
                                    best = d;
                                    DRAG_TO.set(si);
                                }
                            }
                        }
                    }
                    // the held icon follows the pointer; values are worked out first, so that nothing stays borrowed
                    let di = DRAG_ITEM.get();
                    let tx = drag_target_x(di);
                    if di >= 0 {
                        if let Some(it) = ITEMS.borrow_mut().get_mut(di as usize) {
                            it.dx = tx;
                        }
                    }
                    let _ = w12_invalidate(h, None, false);
                    let _ = UpdateWindow(h);
                    start_anim();
                    return LRESULT(0);
                }
            }
            let hit = hit_item(pi, crate::features::bar_place::along(pi, lp_x(lp), lp_y(lp)));
            if hit != HOT.get() {
                HOT.set(hit);
                start_anim();
                if !super::widgets::stage_on() {
                    tip_hover(hit);
                }
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            let mut tr = TRACKING.get();
            tr[pi as usize] = false;
            TRACKING.set(tr);
            if WG_HOVER.get() == pi {
                WG_HOVER.set(-1);
                let _ = w12_invalidate(h, None, false);
            }
            if super::state::DOCK_HPILL.get() == pi && DOCK_HX.get() >= 0.0 {
                super::state::DOCK_HPILL.set(-1);
                DOCK_HX.set(-1.0);
                if super::state::BAR_ZOOM.get() == 2 {
                    start_anim();
                }
                let _ = w12_invalidate(h, None, false);
            }
            let hot = HOT.get();
            if hot >= 0 && hot < NITEMS.get() && ITEMS.borrow().get(hot as usize).map_or(false, |it| it.pill == pi) {
                HOT.set(-1);
                start_anim();
                tip_hide();
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_MBUTTONDOWN => {
            if crate::features::bar_place::wg_idx(pi) >= 0 {
                // widget: maybe a move or resize; a plain click is decided when the button is released
                if m == WM_LBUTTONDOWN {
                    tip_hide();
                    wg_down(h, pi, lp_x(lp), lp_y(lp));
                }
                return LRESULT(0);
            }
            if m == WM_LBUTTONDOWN && super::widgets::bar_edit_down(pi, lp_x(lp), lp_y(lp)) {
                return LRESULT(0);
            }
            let pressed = hit_item(pi, crate::features::bar_place::along(pi, lp_x(lp), lp_y(lp)));
            PRESSED.set(pressed);
            DRAG_CAND.set(false);
            DRAG_ON.set(false);
            let pressed_is_app = pressed >= 0 && ITEMS.borrow().get(pressed as usize).map_or(false, |it| it.ty == IT_APP);
            if m == WM_LBUTTONDOWN && pi < NBOTTOM && pressed_is_app {
                // maybe dragging a program's icon: collect the program slots of this pill
                DRAG_CAND.set(true);
                DRAG_ITEM.set(pressed);
                DRAG_PILL.set(pi);
                let at = crate::features::bar_place::along(pi, lp_x(lp), lp_y(lp));
                DRAG_DOWN_X.set(at);
                DRAG_X.set(at);
                let mut slots = [0i32; MAXITEMS as usize];
                let mut n = 0i32;
                let mut from = -1i32;
                {
                    let items = ITEMS.borrow();
                    let nitems = NITEMS.get().clamp(0, MAXITEMS) as usize;
                    for (i, it) in items.iter().enumerate().take(nitems) {
                        if it.pill == pi && it.ty == IT_APP {
                            if i as i32 == pressed {
                                from = n;
                            }
                            slots[n as usize] = i as i32;
                            n += 1;
                        }
                    }
                }
                NSLOTS.set(n);
                SLOTS.set(slots);
                if from >= 0 {
                    DRAG_FROM.set(from);
                }
                DRAG_TO.set(DRAG_FROM.get());
            }
            super::widgets::edit_capture(h);
            tip_hide();
            let _ = w12_invalidate(h, None, false);
            return LRESULT(0);
        }
        WM_LBUTTONUP | WM_MBUTTONUP => {
            if crate::features::bar_place::wg_idx(pi) >= 0 {
                if m != WM_LBUTTONUP || WG_PILL.get() != pi {
                    return LRESULT(0);
                }
                let moved = wg_up();
                let _ = w12_invalidate(h, None, false);
                let pt = POINT { x: lp_x(lp), y: lp_y(lp) };
                let mut rc: RECT = std::mem::zeroed();
                let _ = GetClientRect(h, &mut rc);
                let sc = crate::features::bar_place::wg_scale(pi); // the widget's click box in basic coordinates (before scaling)
                if !moved && point_in_rect(pt, &rc) {
                    widget_click(pi, (pt.x as f32 / sc) as i32, (pt.y as f32 / sc) as i32);
                }
                return LRESULT(0);
            }
            if DRAG_ON.get() && m == WM_LBUTTONUP {
                // released after dragging: save the order, no click
                DRAG_ON.set(false);
                DRAG_CAND.set(false);
                PRESSED.set(-1);
                let _ = ReleaseCapture();
                finish_drag();
                return LRESULT(0);
            }
            DRAG_CAND.set(false);
            let pt = POINT { x: lp_x(lp), y: lp_y(lp) };
            let hit = hit_item(pi, crate::features::bar_place::along(pi, pt.x, pt.y));
            let pr = PRESSED.get();
            PRESSED.set(-1);
            let _ = ReleaseCapture();
            let _ = w12_invalidate(h, None, false);
            let mut rc: RECT = std::mem::zeroed();
            let _ = GetClientRect(h, &mut rc);
            // While the desktop is being arranged nothing is opened.
            if hit >= 0 && hit == pr && point_in_rect(pt, &rc) && !super::widgets::wg_is_edit_mode() {
                activate_item(hit, m == WM_MBUTTONUP);
            }
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let hit = hit_item(pi, crate::features::bar_place::along(pi, lp_x(lp), lp_y(lp)));
            let mut pt = POINT { x: 0, y: 0 };
            let _ = GetCursorPos(&mut pt);
            tip_hide();
            if crate::features::bar_place::wg_idx(pi) >= 0 {
                wg_menu(h, pi, pt); // widget: size, position, then the shell menu
                return LRESULT(0);
            }
            if super::widgets::bar_edit_menu(pi, crate::features::bar_place::along(pi, lp_x(lp), lp_y(lp))) {
                return LRESULT(0);
            }
            let (ty, app) = if hit >= 0 {
                ITEMS.borrow().get(hit as usize).map_or((-1, -1), |it| (it.ty, it.app))
            } else {
                (-1, -1)
            };
            if ty == IT_APP {
                app_menu(h, pt, app);
            } else if ty == super::state::IT_PRINTER {
                crate::features::printers::menu(pt.x, pt.y, true);
            } else if ty == IT_START && SHELL_MODE.get() {
                crate::features::winx::menu(Some(h)); // shell mode: the Win+X menu above Start
            } else {
                main_menu(h, pt, pi >= P_TOP);
            }
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            // widget: resize pointer over the handle, move pointer while moving
            if crate::features::bar_place::wg_idx(pi) >= 0 && (lp.0 & 0xFFFF) as u32 == HTCLIENT {
                let mut c = super::widgets::edit_cursor();
                let _ = ScreenToClient(h, &mut c);
                let grip = if WG_PILL.get() == pi { WG_MODE.get() >= 3 } else { wg_in_grip(h, c.x, c.y) };
                let cur = if grip {
                    Some(IDC_SIZENWSE)
                } else if WG_PILL.get() == pi && WG_MODE.get() == 2 {
                    Some(IDC_SIZEALL)
                } else {
                    None
                };
                if let Some(cur) = cur {
                    if let Ok(hc) = LoadCursorW(None, cur) {
                        SetCursor(Some(hc));
                    }
                    return LRESULT(1); // TRUE
                }
            }
        }
        WM_CAPTURECHANGED => {
            // the capture was lost during a drag (e.g. Alt+Tab): end it and keep the last position
            if WG_PILL.get() == pi && WG_MODE.get() != 0 {
                wg_up();
            }
        }
        WM_MOUSEWHEEL => {
            if crate::features::bar_place::wg_idx(pi) >= 0 {
                // Ctrl + wheel: makes a widget larger or smaller
                if (wp.0 & 0xFFFF) & (MK_CONTROL.0 as usize) != 0 {
                    wg_step(pi, if wp_hi_signed(wp) > 0 { 0.1 } else { -0.1 });
                }
                return LRESULT(0);
            }
            let mut pt = POINT { x: lp_x(lp), y: lp_y(lp) };
            let _ = ScreenToClient(h, &mut pt);
            let hit = hit_item(pi, crate::features::bar_place::along(pi, pt.x, pt.y));
            if hit >= 0 && ITEMS.borrow().get(hit as usize).map_or(false, |it| it.ty == IT_VOL) {
                let d = wp_hi_signed(wp);
                let n = d.unsigned_abs() / WHEEL_DELTA;
                for _ in 0..n.max(1) {
                    // Through the shell (not send_keys), so that Windows' own volume display doesn't appear
                    super::core_c4b::vol_wheel_post(d > 0);
                }
            }
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            on_dpi(((wp.0 >> 16) & 0xFFFF) as i32); // HIWORD(wp) = the new DPI
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

/// Registers the pills' window class "AetherRSShellPill". Calling it again fails silently.
fn pill_class_register() {
    let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.lpfnWndProc = Some(pill_proc);
    wc.hInstance = HI.get();
    wc.lpszClassName = w!("AetherRSShellPill");
    if let Ok(c) = unsafe { LoadCursorW(None, IDC_ARROW) } {
        wc.hCursor = c;
    }
    let _ = unsafe { RegisterClassExW(&wc) };
}

/// one layered window per pill. `idx` = the pill's index (0..MAXPILLS).
pub fn create_pill(idx: i32) -> HWND {
    // The top pills on the desktop layer aren't topmost: program windows and menus are always above them.
    let top = if crate::features::bar_place::desk_layer(idx) { WINDOW_EX_STYLE(0) } else { WS_EX_TOPMOST };
    let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | top | WS_EX_NOACTIVATE;
    pill_class_register();
    let Ok(h) = (unsafe {
        CreateWindowExW(
            ex,
            w!("AetherRSShellPill"),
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
    }) else {
        return HWND(std::ptr::null_mut());
    };
    unsafe {
        SetWindowLongPtrW(h, GWLP_USERDATA, idx as isize);
        let _ = SetPropW(h, w!("w12l"), Some(HANDLE(1usize as *mut std::ffi::c_void)));
    }
    h
}
