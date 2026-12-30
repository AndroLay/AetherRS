//! The shelf with everything that can be added, its window, mouse and keys.

use std::ffi::c_void;
use aether_widget_sdk::edit::History;
use crate::bar::{PILLS, WG_MODE, WG_PILL};
use crate::prelude::*;
use crate::theme::LIGHT;
use crate::win::{HI, reg_class, s, sf, sync_popup_menu_theme};
use super::bar_edit::{bar_drag_begin, bar_edit_move, bar_edit_up};
use super::bar_shelf::{SEC_BAR, T_BAR_END, T_BAR_STEP, bar_card_click, bar_cards, bar_reset, bar_step};
use super::board::{wg_id_for_pill, wg_scale, wg_slot_to_pill};
use super::change::wg_add;
use super::desktop_menu::{
    CMD_DESK_AUTOARRANGE, CMD_DESK_PRESET_MIN, CMD_DESK_PRESET_POWER, CMD_DESK_PRESET_PROD, CMD_DESK_SNAP,
    wg_handle_desktop_cmd,
};
use super::guides::{wg_guides_free, wg_overlaps};
use super::history::{desk_now, wg_remember, wg_undo, wg_use_board};
use super::moving::{wg_drag, wg_is_edit_mode, wg_set_edit_mode, wg_up};
use super::refresh::invalidate_widget_by_id;
use super::shelf_draw::wg_gallery_paint;
use super::shelf_layout::{
    GAL_SECTIONS, SH_TOOLS, SH_W, T_CANCEL, T_DONE, T_FOLD, T_LAYOUTS, T_REDO, T_TASKBAR, T_UNDO, T_WIDGETS,
    gallery_cards, gallery_hit, gallery_section, shelf_folded, shelf_max, shelf_open_height, shelf_tool_rects,
};
use super::stage::{edit_cursor, stage_make_room, stage_on, stage_retitle, stage_show, stage_wnd};
use super::state::WG;
use super::studio_actions::studio_point_in_panels;
use super::studio_layout::studio_repaint;
use super::studio_shots::studio_pictures_free;

/// The shelf.
pub(super) struct ShelfState {
    /// Floating Widget Gallery / Picker drawer HWND opened from "+ Add widget" in Edit Mode.
    pub(super) wnd: Cell<HWND>,
    /// True while the Widget Gallery drawer is open.
    pub(super) open: Cell<bool>,
    /// Hover hit ID inside the Widget Gallery (-1 none, 0..N widget cards, 100..104 preset/footer buttons).
    pub(super) hover: Cell<i32>,
    /// Section shown: 0 = everything, 1 = on the desktop, then one per category.
    pub(super) section: Cell<usize>,
    /// Scroll position now and where it is heading (px).
    pub(super) scroll: Cell<(f32, f32)>,
    /// What the last step did, shown next to the tools.
    pub(super) note: RefCell<String>,
    /// Typed in the search box.
    pub(super) find: RefCell<String>,
    pub(super) drag: Cell<i32>,
}

impl ShelfState {
    pub(super) const fn new() -> Self {
        Self {
            wnd: Cell::new(HWND(std::ptr::null_mut())),
            open: Cell::new(false),
            hover: Cell::new(-1),
            section: Cell::new(0),
            scroll: Cell::new((0.0, 0.0)),
            note: RefCell::new(String::new()),
            find: RefCell::new(String::new()),
            drag: Cell::new(-1),
        }
    }
}

const WG_SHELF_CLS: PCWSTR = w!("AetherRSWidgetShelf");
static SH_CLOCK: SyncCell<aether_core::anim::FrameClock> = SyncCell::new(aether_core::anim::FrameClock::new());
/// Card under the pressed mouse button and where it was pressed; the pill once it is being dragged.
static SH_DOWN: SyncCell<Cell<(i32, POINT)>> = SyncCell::new(Cell::new((-1, POINT { x: 0, y: 0 })));

pub(super) fn gallery_repaint() {
    if !wg_is_edit_mode() {
        return;
    }
    let h = WG.shelf.wnd.get();
    if !h.0.is_null() {
        let _ = unsafe { InvalidateRect(Some(h), None, false) };
    }
    studio_repaint();
}

pub(super) fn gallery_scroll(h: HWND, by: f32) {
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let max = shelf_max(rc.right as f32);
    let (now, target) = WG.shelf.scroll.get();
    let to = (target + by).clamp(0.0, max);
    if aether_core::anim::is_enabled() {
        WG.shelf.scroll.set((now, to));
        aether_core::anim::beat(h, 1);
    } else {
        WG.shelf.scroll.set((to, to));
        gallery_repaint();
    }
}

/// Is the mouse over the shelf?
pub(super) fn over_shelf() -> bool {
    if stage_on() {
        let mut c = POINT::default();
        let h = stage_wnd();
        if !h.0.is_null() && unsafe { GetCursorPos(&mut c).is_ok() && ScreenToClient(h, &mut c).as_bool() } {
            return studio_point_in_panels(c.x, c.y);
        }
    }
    let (mut c, mut rc) = (POINT::default(), RECT::default());
    // SAFETY: local values; the window is our own.
    unsafe { GetCursorPos(&mut c).is_ok() && GetWindowRect(WG.shelf.wnd.get(), &mut rc).is_ok() && c.x >= rc.left && c.x < rc.right && c.y >= rc.top && c.y < rc.bottom }
}

/// The shelf steps back while something is carried over the desktop.
fn shelf_alpha(a: u8) {
    let a = if stage_on() { 255 } else { a }; // nothing lies under it there
    let _ = unsafe { SetLayeredWindowAttributes(WG.shelf.wnd.get(), windows::Win32::Foundation::COLORREF(0), a, LWA_ALPHA) };
}

/// The pressed card has moved far enough: the widget appears under the mouse and follows it.
fn shelf_drag_begin(card: i32) {
    if WG.shelf.section.get() == SEC_BAR {
        if let Some(&p) = bar_cards().get(card as usize) {
            bar_drag_begin(p, None);
        }
        return;
    }
    let Some(c) = gallery_section(gallery_cards(), WG.shelf.section.get(), &WG.shelf.find.borrow()).into_iter().nth(card as usize) else { return };
    let at = edit_cursor();
    wg_remember();
    let id = match wg_add(&c.id, Some(at)) {
        Ok(id) => id,
        Err(e) => {
            *WG.shelf.note.borrow_mut() = e.into();
            gallery_repaint();
            return;
        }
    };
    let Some(slot) = WG.ids.borrow().iter().position(|s| s.as_deref() == Some(id.as_str())) else { return };
    let pi = wg_slot_to_pill(slot);
    let Some(p) = PILLS.borrow().get(pi as usize).copied() else { return };
    // From here on it is an ordinary drag of a widget (`wg_drag`), only that the shelf holds the mouse.
    WG_PILL.set(pi);
    WG_MODE.set(2);
    WG.moving.down.set(at);
    WG.moving.rect.set(RECT { left: p.x, top: p.y, right: p.x + p.w, bottom: p.y + p.ht });
    WG.moving.scale.set(wg_scale(pi));
    WG.shelf.drag.set(pi);
    shelf_alpha(120);
    gallery_repaint();
}

/// The mouse was released, or taken away (`dropped` = false).
pub(super) fn shelf_drag_end(dropped: bool) {
    let pi = WG.shelf.drag.replace(-1);
    SH_DOWN.set((-1, POINT { x: 0, y: 0 }));
    if pi < 0 {
        return;
    }
    let back = !dropped || over_shelf();
    let id = wg_id_for_pill(pi);
    wg_up();
    shelf_alpha(255);
    if back {
        let b = WG.history.borrow_mut().undo(&desk_now());
        if let Some(b) = b {
            wg_use_board(b);
        }
        WG.shelf.note.borrow_mut().clear();
    } else {
        *WG.shelf.note.borrow_mut() = "Added. Drag its corner to change the size".into();
        if let Some(id) = id {
            invalidate_widget_by_id(&id);
        }
    }
    gallery_repaint();
}

fn shelf_layouts_menu(h: HWND) {
    let Ok(m) = (unsafe { CreatePopupMenu() }) else { return };
    sync_popup_menu_theme(!LIGHT.get());
    let mut rc = RECT::default();
    let snap = WG.board.borrow().config.snap_to_grid;
    let cmd = unsafe {
        if WG.shelf.section.get() == SEC_BAR {
            let _ = crate::lang::AppendMenuW(m, MF_STRING, 9001, w!("Put the taskbar back as it was at first"));
            let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        }
        for (name, cmd) in [("Minimal", CMD_DESK_PRESET_MIN), ("Productivity", CMD_DESK_PRESET_PROD), ("Power user", CMD_DESK_PRESET_POWER)] {
            let w = to_wide_z(name);
            let _ = crate::lang::AppendMenuW(m, MF_STRING, cmd as usize, pcw(&w));
        }
        let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = crate::lang::AppendMenuW(m, MF_STRING, CMD_DESK_AUTOARRANGE as usize, w!("Auto-arrange"));
        let _ = crate::lang::AppendMenuW(m, if snap { MF_STRING | MF_CHECKED } else { MF_STRING }, CMD_DESK_SNAP as usize, w!("Snap to grid"));
        let _ = GetClientRect(h, &mut rc);
        let r = shelf_tool_rects(rc.right as f32)[2];
        let mut pt = POINT { x: r.left as i32, y: r.top as i32 - s(6.0) };
        let _ = ClientToScreen(h, &mut pt);
        let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_BOTTOMALIGN | TPM_LEFTALIGN, pt.x, pt.y, None, h, None).0;
        let _ = DestroyMenu(m);
        c
    };
    if cmd == 9001 {
        return bar_reset();
    }
    if cmd != 0 {
        wg_remember();
        let _ = wg_handle_desktop_cmd(cmd);
        *WG.shelf.note.borrow_mut() = if cmd == CMD_DESK_SNAP { String::new() } else { "Layout changed. Undo brings yours back".into() };
    }
}

/// Another section, with what it changes about the picture above.
pub(super) fn shelf_section(sec: usize) {
    WG.shelf.section.set(sec);
    WG.shelf.scroll.set((0.0, 0.0));
    WG.shelf.note.borrow_mut().clear();
    if shelf_folded() {
        wg_gallery_show(true);
    }
    gallery_repaint();
    stage_retitle();
}

pub(super) fn gallery_click(h: HWND, hit: i32) {
    match hit {
        T_UNDO => wg_undo(false),
        T_REDO => wg_undo(true),
        T_LAYOUTS => shelf_layouts_menu(h),
        T_FOLD => return wg_gallery_show(shelf_folded()),
        T_CANCEL => {
            let b = WG.history.borrow().cancel();
            if let Some(b) = b {
                wg_use_board(b);
            }
            return wg_set_edit_mode(false);
        }
        T_DONE => return wg_set_edit_mode(false),
        T_WIDGETS if WG.shelf.section.get() != SEC_BAR => {}
        T_WIDGETS => return shelf_section(0),
        T_TASKBAR => return shelf_section(SEC_BAR),
        100..=199 => {
            return shelf_section(((hit - 100) as usize).min(GAL_SECTIONS.len() - 1));
        }
        T_BAR_STEP..T_BAR_END => return bar_step(hit),
        0..=99 if WG.shelf.section.get() == SEC_BAR => {
            if let Some(&p) = bar_cards().get(hit as usize) {
                bar_card_click(p);
            }
            return;
        }
        0..=99 => {
            let card = gallery_section(gallery_cards(), WG.shelf.section.get(), &WG.shelf.find.borrow()).into_iter().nth(hit as usize);
            if let Some(c) = card {
                wg_remember();
                let note = match wg_add(&c.id, None) {
                    Err(e) => e.to_string(),
                    Ok(id) if wg_overlaps(&id) => format!("{} added on top: no free space", c.title),
                    Ok(_) => format!("{} added", c.title),
                };
                *WG.shelf.note.borrow_mut() = note;
            }
        }
        _ => return,
    }
    gallery_repaint();
}

pub(super) fn shelf_find(f: impl FnOnce(&mut String)) {
    f(&mut WG.shelf.find.borrow_mut());
    WG.shelf.scroll.set((0.0, 0.0));
    if shelf_folded() {
        wg_gallery_show(true);
    }
    gallery_repaint();
}

unsafe extern "system" fn wg_gallery_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let pt = || POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
    let ctrl = || unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
    match msg {
        WM_PAINT => wg_gallery_paint(h),
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEMOVE => {
            if bar_edit_move() {
                return LRESULT(0);
            }
            if WG.shelf.drag.get() >= 0 {
                wg_drag(WG.shelf.drag.get());
                return LRESULT(0);
            }
            let p = pt();
            let (card, from) = SH_DOWN.get();
            if card >= 0 && ((p.x - from.x).abs() > s(6.0) || (p.y - from.y).abs() > s(6.0)) {
                SH_DOWN.set((-1, from));
                shelf_drag_begin(card);
                return LRESULT(0);
            }
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: h,
                dwHoverTime: 0,
            };
            let _ = unsafe { TrackMouseEvent(&mut tme) };
            let hit = gallery_hit(h, p.x, p.y);
            if WG.shelf.hover.replace(hit) != hit {
                if hit >= 0 && WG.shelf.section.get() == SEC_BAR {
                    WG.shelf.note.borrow_mut().clear(); // the message was about the thing before
                }
                gallery_repaint();
            }
        }
        windows::Win32::UI::Controls::WM_MOUSELEAVE => {
            if WG.shelf.hover.replace(-1) != -1 {
                gallery_repaint();
            }
        }
        WM_LBUTTONDOWN => {
            let p = pt();
            let hit = gallery_hit(h, p.x, p.y);
            if (0..100).contains(&hit) {
                SH_DOWN.set((hit, p));
                unsafe { SetCapture(h) };
            }
        }
        WM_LBUTTONUP => {
            if bar_edit_up(true) {
                return LRESULT(0);
            }
            if WG.shelf.drag.get() >= 0 {
                shelf_drag_end(true);
                return LRESULT(0);
            }
            if SH_DOWN.replace((-1, POINT { x: 0, y: 0 })).0 >= 0 {
                let _ = unsafe { ReleaseCapture() };
            }
            let p = pt();
            gallery_click(h, gallery_hit(h, p.x, p.y));
        }
        WM_CAPTURECHANGED => {
            bar_edit_up(false);
            // `shelf_drag_end` takes the number first, so its own ReleaseCapture ends up here with nothing to do.
            if WG.shelf.drag.get() >= 0 {
                shelf_drag_end(false);
            }
            SH_DOWN.set((-1, POINT { x: 0, y: 0 }));
        }
        WM_MOUSEWHEEL => gallery_scroll(h, -((wp.0 >> 16) as u16 as i16 as f32) / 120.0 * sf(160.0)),
        WM_MOUSEHWHEEL => gallery_scroll(h, ((wp.0 >> 16) as u16 as i16 as f32) / 120.0 * sf(160.0)),
        WM_TIMER => {
            let (now, to) = WG.shelf.scroll.get();
            let next = now + (to - now) * aether_core::anim::part_in(0.5, SH_CLOCK.step());
            let done = (to - next).abs() < 0.7;
            WG.shelf.scroll.set((if done { to } else { next }, to));
            if done {
                aether_core::anim::beat_end(h, 1);
                SH_CLOCK.start();
            }
            gallery_repaint();
        }
        WM_CHAR => match char::from_u32(wp.0 as u32) {
            Some(c) if !c.is_control() && WG.shelf.find.borrow().chars().count() < 40 => shelf_find(|f| f.push(c)),
            _ => {}
        },
        WM_KEYDOWN => match wp.0 as u16 {
            0x1B if WG.shelf.drag.get() >= 0 || WG.bar.drag.borrow().is_some() => {
                let _ = unsafe { ReleaseCapture() };
            }
            0x1B if !WG.shelf.find.borrow().is_empty() => shelf_find(String::clear),
            0x1B => wg_set_edit_mode(false),
            0x08 => shelf_find(|f| {
                f.pop();
            }),
            0x5A if ctrl() => wg_undo(false),
            0x59 if ctrl() => wg_undo(true),
            0x25 => gallery_scroll(h, -sf(160.0)),
            0x27 => gallery_scroll(h, sf(160.0)),
            0x21 => gallery_scroll(h, -sf(700.0)),
            0x22 => gallery_scroll(h, sf(700.0)),
            _ => {}
        },
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    LRESULT(0)
}

/// Place of the shelf: in the middle, right above the taskbar.
fn shelf_rect(work: &RECT, open: bool) -> (i32, i32, i32, i32) {
    let w = s(SH_W).min(work.right - work.left - s(24.0));
    let h = if open { shelf_open_height().ceil() as i32 } else { s(SH_TOOLS) };
    (work.left + (work.right - work.left - w) / 2, work.bottom - s(12.0) - h, w, h)
}

/// The shelf with its widgets (`open`), or only the row of tools.
/// The keyboard goes to the shelf: Esc, undo, and typing to search.
fn shelf_keys() {
    let h = if stage_on() { stage_wnd() } else { WG.shelf.wnd.get() };
    if !h.0.is_null() {
        // SAFETY: our own window. Windows may refuse; then a click does it.
        let _ = unsafe { SetForegroundWindow(h) };
    }
}

pub(super) fn wg_gallery_show(open: bool) {
    WG.shelf.open.set(open);
    if !wg_is_edit_mode() {
        return;
    }
    if stage_on() {
        studio_repaint();
        return;
    }
    let m = crate::monitors::target_monitor();
    // The taskbar is part of the picture then, and the shelf has the whole lower edge.
    let (x, y, w, h) = shelf_rect(if stage_on() { &m.monitor } else { &m.work }, open);
    stage_make_room(h);
    let mut hwnd = WG.shelf.wnd.get();
    if hwnd.0.is_null() {
        reg_class(WG_SHELF_CLS, Some(wg_gallery_proc), WNDCLASS_STYLES(0), true);
        hwnd = unsafe {
            CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED, WG_SHELF_CLS, w!("Edit desktop"), WS_POPUP, x, y, w, h, None, None, Some(HI.get()), None)
        }
        .unwrap_or_default();
        if hwnd.0.is_null() {
            return;
        }
        WG.shelf.wnd.set(hwnd);
        shelf_alpha(255);
        let corner = aether_core::corners::dwm();
        let _ = unsafe {
            windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(
                hwnd,
                windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(33),
                &corner as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            )
        };
    }
    let _ = unsafe { SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_SHOWWINDOW) };
    shelf_keys();
    gallery_repaint();
}

/// Edit mode begins or ends.
pub(super) fn wg_shelf_show(show: bool) {
    if show {
        *WG.history.borrow_mut() = History::begin(&desk_now());
        WG.shelf.section.set(0);
        WG.shelf.scroll.set((0.0, 0.0));
        WG.shelf.note.borrow_mut().clear();
        WG.shelf.find.borrow_mut().clear();
        WG.shelf.open.set(true);
        stage_show(true);
        // Only fall back to the legacy bottom shelf if the fullscreen 3-panel Studio stage could not open.
        if !stage_on() {
            wg_gallery_show(true);
        }
        return;
    }
    stage_show(false);
    studio_pictures_free();
    WG.shelf.drag.set(-1);
    bar_edit_up(false);
    wg_guides_free();
    WG.shelf.open.set(false);
    WG.shelf.hover.set(-1);
    *WG.history.borrow_mut() = History::new();
    // The window goes away for good: outside edit mode it costs nothing.
    let h = WG.shelf.wnd.replace(HWND(std::ptr::null_mut()));
    if !h.0.is_null() {
        let _ = unsafe { DestroyWindow(h) };
    }
}
