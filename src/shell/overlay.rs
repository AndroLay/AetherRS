//! Shell mode: Alt+Tab (SWITCH) and Task View (TV). Three windows are made when it opens and destroyed afterwards:
//! OV_BG (wallpaper, only Task View), OV_UI (layered, takes mouse and keyboard), OV_TH (DWM thumbnails, clicks pass
//! through, on top).
use super::prelude::*;
use windows::Win32::Graphics::Dwm::{
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION,
    DWM_TNP_RECTSOURCE, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};
use crate::switcher_logic as alt;
use std::sync::atomic::Ordering;
use std::time::Instant;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::UI::Shell::{SHGetFileInfoW, SHGetImageList, SHFILEINFOW, SHGFI_SYSICONINDEX, SHIL_JUMBO};
use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;
use windows::Win32::Graphics::Imaging::IWICBitmapSource;
use windows::core::BSTR;
use windows::Win32::System::Com::{CoInitializeEx, IDispatch, IDispatch_Impl, ITypeInfo, COINIT_APARTMENTTHREADED, DISPATCH_FLAGS, DISPPARAMS, EXCEPINFO};
use windows::Win32::System::Variant::{VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_I4};
use windows::Win32::UI::Accessibility::{IAccessible, IAccessible_Impl, LresultFromObject, NotifyWinEvent};

/// Most window cards. 64, so that every task window is shown (Alt+Tab and Task View).
const OV_ITEM_MAX: usize = 64;

/// One window card. `th` = its DWM thumbnail (0 when there is none yet).
#[derive(Clone, Copy)]
struct OvItem {
    h: HWND,
    app: i32,
    card: RECT,
    thumb: RECT,
    th: isize,
    asp: f32,
    title: [u16; 128],
    /// Snap group (Alt+Tab): number of members (0 = a single window). Member 0 = `h`.
    gn: u8,
    gh: [HWND; 4],
    /// The part of the thumbnail area each member takes (left, top, right, bottom).
    gf: [[f32; 4]; 4],
    /// DWM thumbnails of members 1..3 (member 0 uses `th`).
    gth: [isize; 4],
    /// Alt+Tab reel styles: 1 = the selected card, less for its neighbours.
    dim: f32,
    /// The live preview was last set to be visible (checked by the self-test).
    live: bool,
}

fn ov_item_new(w: HWND) -> OvItem {
    let mut title = [0u16; 128];
    unsafe { GetWindowTextW(w, &mut title) };
    OvItem {
        h: w,
        app: ov_app_of(w),
        card: RECT::default(),
        thumb: RECT::default(),
        th: 0,
        asp: ov_aspect(w),
        title,
        gn: 0,
        gh: [HWND(std::ptr::null_mut()); 4],
        gf: [[0.0; 4]; 4],
        gth: [0; 4],
        dim: 1.0,
        live: false,
    }
}

/// Alt+Tab: joins the windows of a snap group into one card (at the place of the member used last).
fn sw_group_items() {
    // The cards are in window order; the borrow ends before snap_groups calls Win32.
    let zorder: Vec<HWND> = OV_ITEMS.borrow().iter().filter(|it| it.gn == 0).map(|it| it.h).collect();
    let groups = super::snap::snap_groups(&zorder);
    if groups.is_empty() {
        return;
    }
    let mut items = OV_ITEMS.borrow_mut();
    let mut group_cards: Vec<(usize, OvItem)> = Vec::new();
    let mut mem_snapshot: Vec<OvItem> = Vec::new();
    for g in groups {
        let pos: Vec<usize> = g.iter().filter_map(|(h, _)| items.iter().position(|it| it.h == *h && it.gn == 0)).collect();
        if pos.len() < 2 {
            continue;
        }
        let first = *pos.iter().min().unwrap_or(&0);
        let mut it = items[first];
        it.gn = 0;
        // Members: the card's frontmost window first, then the others.
        let mut members: Vec<(HWND, [f32; 4])> = g.iter().filter(|(h, _)| items.iter().any(|x| x.h == *h)).cloned().collect();
        if let Some(k) = members.iter().position(|(h, _)| *h == it.h) {
            let m = members.remove(k);
            members.insert(0, m);
        }
        for (k, (h, f)) in members.iter().take(4).enumerate() {
            it.gh[k] = *h;
            it.gf[k] = *f;
            it.gn += 1;
            if let Some(mi_item) = items.iter().find(|x| x.h == *h && x.gn == 0) {
                mem_snapshot.push(*mi_item);
            }
        }
        // The card has the proportions of the screen's work area.
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if unsafe { GetMonitorInfoW(MonitorFromWindow(it.h, MONITOR_DEFAULTTONEAREST), &mut mi) }.as_bool() {
            let w = (mi.rcWork.right - mi.rcWork.left) as f32;
            let h = (mi.rcWork.bottom - mi.rcWork.top) as f32;
            if w > 0.0 && h > 0.0 {
                it.asp = (w / h).clamp(0.6, 2.4);
            }
        }
        group_cards.push((first, it));
    }
    // Keep EVERY window's own card AND show the snap group's card next to them (like Windows 11), so that the user
    // can pick one program OR the whole group.
    group_cards.sort_by(|a, b| b.0.cmp(&a.0));
    for (pos, gcard) in group_cards {
        // The group of the window in front stands behind the two windows used last: a short Alt+Tab goes to the other
        // window, not to the one that is in front already.
        let insert_at = if pos == 0 { 2 } else { pos }.min(items.len());
        items.insert(insert_at, gcard);
    }
    SW_MEMBERS.borrow_mut().extend(mem_snapshot);
}

/// Group members whose cards were joined (for icon and name). Emptied by `ov_close`.
static SW_MEMBERS: SyncCell<RefCell<Vec<OvItem>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Member `k` of group card `it` (member 0 = the card itself).
fn sw_member(it: &OvItem, k: usize) -> OvItem {
    if k == 0 {
        return *it;
    }
    SW_MEMBERS.borrow().iter().find(|m| m.h == it.gh[k]).copied().unwrap_or_else(|| ov_item_new(it.gh[k]))
}

/// Name of a card: the title of its window, or the apps of a group ("Zen + Notepad").
fn sw_label(it: &OvItem) -> String {
    if it.gn == 0 {
        return sw_name(it);
    }
    let mut names: Vec<String> = Vec::new();
    for k in 0..it.gn as usize {
        let m = sw_member(it, k);
        let app = APPS.borrow().get(m.app.max(0) as usize).filter(|_| m.app >= 0).map(|a| a.name.clone()).filter(|n| !n.is_empty());
        names.push(app.unwrap_or_else(|| sw_name(&m)));
    }
    names.join(" + ")
}

/// A group as a small picture of its layout: one tile per window where it stands, with its icon.
fn sw_draw_layout(it: &OvItem, x: f32, y: f32, w: f32, h: f32, light: bool) {
    let tile = if light { rgba(0, 0, 0, 0.12) } else { rgba(255, 255, 255, 0.17) };
    let gap = (w * 0.02).max(1.0);
    for k in 0..it.gn as usize {
        let f = it.gf[k];
        let (l, t, r, b) = (x + w * f[0] + gap, y + h * f[1] + gap, x + w * f[2] - gap, y + h * f[3] - gap);
        fill_rr(l, t, r, b, (w * 0.07).min(sf(7.0)), tile, 1.0);
        let sz = ((r - l).min(b - t) * 0.74).min(sf(36.0));
        sw_draw_item_icon(&sw_member(it, k), (l + r - sz) / 2.0, (t + b - sz) / 2.0, sz);
    }
}

/// The rectangle of member `k` in the card's thumbnail area (with a small gap, like Windows).
fn sw_member_rect(it: &OvItem, k: usize) -> RECT {
    let t = it.thumb;
    let (w, h) = ((t.right - t.left) as f32, (t.bottom - t.top) as f32);
    let f = it.gf[k];
    let gap = s(2.0);
    RECT {
        left: t.left + (w * f[0]) as i32 + if f[0] > 0.0 { gap } else { 0 },
        top: t.top + (h * f[1]) as i32 + if f[1] > 0.0 { gap } else { 0 },
        right: t.left + (w * f[2]) as i32 - if f[2] < 1.0 { gap } else { 0 },
        bottom: t.top + (h * f[3]) as i32 - if f[3] < 1.0 { gap } else { 0 },
    }
}

// The state of Alt+Tab and Task View. All private to this module.
static OV_ITEMS: SyncCell<RefCell<Vec<OvItem>>> = SyncCell::new(RefCell::new(Vec::new()));
static OV_SEL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
static OV_HOT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
static OV_HOT_X: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static OV_MODE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(OV_NONE));
static OV_SHOWN: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static OV_TRACK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static OV_UI: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
static OV_TH: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
static OV_BG: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
/// The part of the screen (screen coordinates) covered by the overlay.
static OV_RC: SyncCell<Cell<RECT>> = SyncCell::new(Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }));
/// The desktop cards of Task View; index `VD_COUNT` = "New desktop".
static OV_DK: SyncCell<RefCell<[RECT; VD_MAX as usize + 1]>> =
    SyncCell::new(RefCell::new([RECT { left: 0, top: 0, right: 0, bottom: 0 }; VD_MAX as usize + 1]));
static OV_DK_TH: SyncCell<RefCell<[isize; VD_MAX as usize]>> = SyncCell::new(RefCell::new([0; VD_MAX as usize]));
static OV_BG_TH: SyncCell<Cell<isize>> = SyncCell::new(Cell::new(0));
static OV_DK_HOT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
static OV_DK_HOT_X: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
// Task View window drag-and-drop onto Virtual Desktops (Part E4)
static TV_DRAG_ITEM: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
static TV_DRAG_ON: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static TV_DRAG_PT0: SyncCell<Cell<POINT>> = SyncCell::new(Cell::new(POINT { x: 0, y: 0 }));
static TV_DRAG_CUR: SyncCell<Cell<POINT>> = SyncCell::new(Cell::new(POINT { x: 0, y: 0 }));
/// Task View inline virtual desktop rename state (`-1` = inactive, `0..VD_COUNT` = active card).
static TV_RENAME_IDX: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
static TV_RENAME_BUF: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));

fn tv_rename_start(desk_idx: i32) {
    if desk_idx < 0 || desk_idx >= VD_COUNT.get() {
        return;
    }
    let cur = super::tasks_ui::vd_name(desk_idx);
    *TV_RENAME_BUF.borrow_mut() = cur;
    TV_RENAME_IDX.set(desk_idx);
    ov_render();
}

fn tv_rename_commit() {
    let idx = TV_RENAME_IDX.replace(-1);
    if idx >= 0 {
        let val = TV_RENAME_BUF.borrow().clone();
        super::tasks_ui::vd_set_name(idx, &val);
        ov_render();
    }
}

fn tv_rename_cancel() {
    if TV_RENAME_IDX.replace(-1) >= 0 {
        ov_render();
    }
}
/// The state of Alt+Tab.
static AT_STATE: SyncCell<Cell<W12AltTab>> = SyncCell::new(Cell::new(W12AltTab { state: 0, alt_vk: 0 }));

// Alt+Tab like in Windows (`ov_render_switch`): one card per program (title + icon above, DWM thumbnail below) in
// rows in the middle of the screen, arranged like Task View (`ov_layout`). Tab / right arrow go forward, Shift+Tab /
// left arrow back (±1); up/down go to the row above or below (`sw_vstep`). The highlight glides (`SW_GLIDE`) and the
// background is blurred (`SW_BLUR`). Basic values in DIP (times `sf`).
/// The thumbnail height to start with at 100% scale; `w12_flow_layout` makes it smaller when the cards don't fit.
const SW_THUMB_H0: f32 = 180.0;
/// Largest panel (part of the screen's width and height).
const SW_MAX_W_FRAC: f32 = 0.92;
const SW_MAX_H_FRAC: f32 = 0.70;
/// The panel's padding at 100% scale.
const SW_PAD0: f32 = 12.0;
/// Space between icon and title, and between the card's edge and its content.
const SW_TEXT_GAP0: f32 = 8.0;
/// The small icon in the card's title.
const SW_HEAD_ICON0: f32 = 20.0;
/// The large icon: in the middle of windows without a thumbnail (e.g. minimized); also the size kept in the icon
/// cache.
const SW_BIG_ICON0: f32 = 64.0;
/// Corner radius of the panel.
const SW_PANEL_RAD0: f32 = 8.0;
/// Corner radius of cards and highlight.
const SW_ROW_RAD0: f32 = 8.0;
/// Duration of the panel's fade-in (ms) and the time between its steps.
const SW_FADE_MS: u32 = 120;
const SW_FADE_STEP_MS: u32 = 16;
/// Timer of the Alt+Tab fade-in (local; `state.rs` uses ids 1–4).
const TKT_SWFADE: i32 = 5;
/// Timer of the Alt+Tab highlight (`SW_GLIDE`).
const TKT_SWGLIDE: i32 = 6;
/// Timer of Task View's opening, closing and desktop changes (`TV_ANIM`).
const TKT_TVANIM: i32 = 7;
/// Task View animation phase: 0 = idle, 1 = entering, 2 = exiting.
static TV_PHASE: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(0));
static TV_ANIM_T0: SyncCell<Cell<Option<Instant>>> = SyncCell::new(Cell::new(None));
static TV_ANIM_FROM: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static TV_ANIM_P: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(1.0));
static TV_CLOSE_ACTIVATE: SyncCell<Cell<Option<HWND>>> = SyncCell::new(Cell::new(None));
static TV_SW_T0: SyncCell<Cell<Option<Instant>>> = SyncCell::new(Cell::new(None));
static TV_SW_DIR: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// Duration of the highlight's move (ms) and the time between its steps.
const SW_GLIDE_MS: u128 = 140;
const SW_GLIDE_STEP_MS: u32 = 16;
/// The `lp` of `TK_SW_STEP` for up/down (left and right use ±1).
const SW_VSTEP_UP: isize = 100;
const SW_VSTEP_DOWN: isize = 101;
/// How far apart (px) two cards may be and still count as one row.
const SW_ROW_TOL: i32 = 4;
/// The highlight on its way from the old card to the new one (panel coordinates).
#[derive(Clone, Copy)]
struct SwGlide {
    from: RECT,
    to: RECT,
    t0: Instant,
}
static SW_GLIDE: SyncCell<Cell<Option<SwGlide>>> = SyncCell::new(Cell::new(None));
static SW_FADE_T0: SyncCell<Cell<Option<Instant>>> = SyncCell::new(Cell::new(None));
static SW_BOOST: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

fn sw_boost_set(on: bool) {
    let was = SW_BOOST.get();
    if on && !was {
        SW_BOOST.set(true);
        aether_core::anim::boost_begin();
    } else if !on && was {
        SW_BOOST.set(false);
        aether_core::anim::boost_end();
    }
}
/// The blurred background of the Alt+Tab panel (premultiplied BGRA, the size of `OV_RC`). Empty = no blur.
static SW_BLUR: SyncCell<RefCell<Vec<u8>>> = SyncCell::new(RefCell::new(Vec::new()));
/// Its size; it is a quarter of the panel each way and is stretched while drawing.
static SW_BLUR_SIZE: SyncCell<Cell<(u32, u32)>> = SyncCell::new(Cell::new((0, 0)));
/// The same on the graphics side, with the generation of the render target. Made once, not for every frame.
static SW_BLUR_BR: SyncCell<RefCell<Option<(i32, windows::Win32::Graphics::Direct2D::ID2D1BitmapBrush)>>> = SyncCell::new(RefCell::new(None));

fn sw_blur_drop() {
    SW_BLUR.borrow_mut().clear();
    *SW_BLUR_BR.borrow_mut() = None;
}

/// Draw the blurred background of the panel. False = there is none.
fn sw_blur_draw(rt: &ID2D1DCRenderTarget, w: f32, h: f32, rad: f32) -> bool {
    use windows::Win32::Graphics::Direct2D::{D2D1_BITMAP_BRUSH_PROPERTIES, D2D1_EXTEND_MODE_CLAMP};
    let (sw, sh) = SW_BLUR_SIZE.get();
    if SW_BLUR.borrow().is_empty() || sw == 0 || sh == 0 {
        return false;
    }
    let mut br = SW_BLUR_BR.borrow_mut();
    if br.as_ref().is_none_or(|b| b.0 != RT_GEN.get()) {
        let px = SW_BLUR.borrow();
        let Some(bmp) = d2d_bitmap_bgra(rt, sw, sh, px.as_slice(), sw * 4) else { return false };
        let p = D2D1_BITMAP_BRUSH_PROPERTIES { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR };
        // SAFETY: a bitmap of this render target.
        let Ok(b) = (unsafe { rt.CreateBitmapBrush(&bmp, Some(&p), None) }) else { return false };
        *br = Some((RT_GEN.get(), b));
    }
    let Some((_, b)) = br.as_ref() else { return false };
    // SAFETY: drawing between BeginDraw and EndDraw of the caller.
    unsafe {
        b.SetTransform(&windows_numerics::Matrix3x2 { M11: w / sw as f32, M12: 0.0, M21: 0.0, M22: h / sh as f32, M31: 0.0, M32: 0.0 });
        rt.FillRoundedRectangle(&ov_rr(0.0, 0.0, w, h, rad), b);
    }
    true
}

/// Large icons by key (the program's exe, or `#<hwnd>` for windows without a program). Filled when the overlay opens;
/// otherwise the taskbar's `App.icon` is used.
static SW_ICONS: SyncCell<RefCell<Vec<(String, Icon)>>> = SyncCell::new(RefCell::new(Vec::new()));

fn ov_rc(l: i32, t: i32, r: i32, b: i32) -> RECT {
    RECT { left: l, top: t, right: r, bottom: b }
}

/// `OffsetRect`.
fn ov_rc_off(rc: &mut RECT, dx: i32, dy: i32) {
    rc.left += dx;
    rc.right += dx;
    rc.top += dy;
    rc.bottom += dy;
}

/// `IsRectEmpty`.
fn ov_rc_empty(rc: &RECT) -> bool {
    rc.right <= rc.left || rc.bottom <= rc.top
}

/// left/top inclusive, right/bottom exclusive.
fn ov_pt_in(rc: &RECT, x: i32, y: i32) -> bool {
    x >= rc.left && x < rc.right && y >= rc.top && y < rc.bottom
}

/// the app that owns window `h`, or -1.
fn ov_app_of(h: HWND) -> i32 {
    let apps = APPS.borrow();
    for (a, app) in apps.iter().enumerate() {
        if app.wins.contains(&h) {
            return a as i32;
        }
    }
    -1
}

/// width/height, limited to 0.6..2.4. Minimized windows use rcNormalPosition.
fn ov_aspect(h: HWND) -> f32 {
    let mut r = RECT::default();
    let mut got = false;
    if unsafe { IsIconic(h) }.as_bool() {
        let mut wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if unsafe { GetWindowPlacement(h, &mut wp) }.is_ok() {
            r = wp.rcNormalPosition;
            got = true;
        }
    }
    if !got {
        let _ = unsafe { GetWindowRect(h, &mut r) };
    }
    let w = (r.right - r.left) as f32;
    let ht = (r.bottom - r.top) as f32;
    if w < 1.0 || ht < 1.0 {
        return 1.6;
    }
    let a = w / ht;
    if a < 0.6 {
        0.6
    } else if a > 2.4 {
        2.4
    } else {
        a
    }
}

/// releases every window and desktop thumbnail.
fn ov_unthumb() {
    {
        let mut items = OV_ITEMS.borrow_mut();
        for it in items.iter_mut() {
            if it.th != 0 {
                let _ = unsafe { DwmUnregisterThumbnail(it.th) };
                it.th = 0;
            }
            for t in it.gth.iter_mut() {
                if *t != 0 {
                    let _ = unsafe { DwmUnregisterThumbnail(*t) };
                    *t = 0;
                }
            }
        }
    }
    let mut dk = OV_DK_TH.borrow_mut();
    for t in dk.iter_mut() {
        if *t != 0 {
            let _ = unsafe { DwmUnregisterThumbnail(*t) };
            *t = 0;
        }
    }
}

/// fills the cards from the task windows (in window order). The active window goes to index 0.
fn ov_collect() {
    let fg = unsafe { GetForegroundWindow() };
    let mut v: Vec<OvItem> = Vec::new();
    let mut w = unsafe { GetTopWindow(None) }.unwrap_or_default();
    while !w.0.is_null() && v.len() < OV_ITEM_MAX {
        if is_task_window(w) {
            v.push(ov_item_new(w));
        }
        w = unsafe { GetWindow(w, GW_HWNDNEXT) }.unwrap_or_default();
    }
    // The active window is always first (another topmost window can be above it).
    if let Some(i) = v.iter().skip(1).position(|it| it.h == fg).map(|p| p + 1) {
        let t = v.remove(i);
        v.insert(0, t);
    }
    *OV_ITEMS.borrow_mut() = v;
}

/// arranges the cards in centered rows; the thumbnails get smaller until everything fits. Coordinates from (0,0).
/// Gives (outW, outH).
fn ov_layout(max_w: f32, max_h: f32, th0: f32) -> (f32, f32) {
    let mut items = OV_ITEMS.borrow_mut();
    let n = items.len().min(OV_ITEM_MAX);
    let mut asp = [0f32; OV_ITEM_MAX];
    for (i, it) in items.iter().take(n).enumerate() {
        asp[i] = it.asp;
    }
    let p = W12FlowParams {
        max_w,
        max_h,
        th0,
        header: sf(34.0),
        pad: sf(6.0),
        gap: sf(14.0),
        min_th: sf(56.0),
        shrink: 0.88,
    };
    let mut card = [W12RectF::default(); OV_ITEM_MAX];
    let mut thumb = [W12RectF::default(); OV_ITEM_MAX];
    let (mut out_w, mut out_h) = (0f32, 0f32);
    w12_flow_layout(
        &asp[..n],
        n as i32,
        &p,
        &mut card[..n],
        &mut thumb[..n],
        &mut out_w,
        &mut out_h,
    );
    for (i, it) in items.iter_mut().take(n).enumerate() {
        let c = card[i];
        let t = thumb[i];
        it.card = ov_rc(c.l as i32, c.t as i32, c.r as i32, c.b as i32);
        it.thumb = ov_rc(t.l as i32, t.t as i32, t.r as i32, t.b as i32);
    }
    (out_w, out_h)
}

/// moves all cards and thumbnails.
fn ov_offset(dx: i32, dy: i32) {
    for it in OV_ITEMS.borrow_mut().iter_mut() {
        ov_rc_off(&mut it.card, dx, dy);
        ov_rc_off(&mut it.thumb, dx, dy);
    }
}

/// places a DWM thumbnail with an opacity (for Task View's transitions).
fn ov_thumb_props_alpha(th: isize, mut dst: RECT, src: Option<&RECT>, fit: bool, visible: bool, opacity: u8) {
    if fit {
        if let Ok(sz) = unsafe { DwmQueryThumbnailSourceSize(th) } {
            if sz.cx > 0 && sz.cy > 0 {
                let bw = (dst.right - dst.left) as f32;
                let bh = (dst.bottom - dst.top) as f32;
                let sx = sz.cx as f32;
                let sy = sz.cy as f32;
                let k = if bw / sx < bh / sy { bw / sx } else { bh / sy };
                let w = sx * k;
                let h = sy * k;
                dst.left += ((bw - w) / 2.0) as i32;
                dst.top += ((bh - h) / 2.0) as i32;
                dst.right = dst.left + w as i32;
                dst.bottom = dst.top + h as i32;
            }
        }
    }
    let mut p = DWM_THUMBNAIL_PROPERTIES::default();
    let mut flags = DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY;
    if src.is_some() {
        flags |= DWM_TNP_RECTSOURCE;
    }
    p.dwFlags = flags;
    p.rcDestination = dst;
    if let Some(s) = src {
        p.rcSource = *s;
    }
    p.fVisible = BOOL::from(visible && opacity > 0);
    p.opacity = opacity;
    p.fSourceClientAreaOnly = BOOL(0);
    let _ = unsafe { DwmUpdateThumbnailProperties(th, &p) };
}

/// places a DWM thumbnail. `fit` = letterbox (keeps the source's proportions).
fn ov_thumb_props(th: isize, dst: RECT, src: Option<&RECT>, fit: bool, visible: bool) {
    ov_thumb_props_alpha(th, dst, src, fit, visible, 255);
}

/// Best desktop HWND for Task View wallpaper & virtual desktop preview thumbnails:
/// uses Wallpaper Engine's live `WorkerW` container when active, otherwise AetherRS `DESK`.
fn tv_desktop_source() -> HWND {
    if let Some(live_we) = super::wallapps::primary_live_container() {
        return live_we;
    }
    DESK.get()
}

/// Compute eased animation parameters `(bg_p, strip_dy, card_scale, card_dy, card_dx, alpha_f)` for Task View.
fn tv_anim_params(card_idx: usize) -> (f32, f32, f32, f32, f32, f32) {
    let p = TV_ANIM_P.get().clamp(0.0, 1.0);
    let phase = TV_PHASE.get();
    let quality = aether_core::anim::preset() == aether_core::anim::AnimPreset::Quality;
    let eased = if phase == 2 {
        // Smooth ease-in-out on exit
        p * p * (3.0 - 2.0 * p)
    } else if quality {
        // Crisp quintic ease-out on enter
        let inv = 1.0 - p;
        1.0 - inv * inv * inv * inv * inv
    } else {
        let inv = 1.0 - p;
        1.0 - inv * inv * inv
    };
    let card_p = if phase == 1 && quality && p < 0.999 {
        let delay = (card_idx.min(8) as f32) * 0.032;
        let local = ((p - delay) / (1.0 - delay).max(0.1)).clamp(0.0, 1.0);
        let inv = 1.0 - local;
        1.0 - inv * inv * inv * inv
    } else {
        eased
    };
    let strip_dy = -(1.0 - eased) * sf(24.0);
    let card_scale = 0.91 + 0.09 * card_p;
    let card_dy = (1.0 - card_p) * sf(22.0);
    let mut card_dx = 0.0f32;
    let mut sw_alpha = 1.0f32;
    if let Some(st0) = TV_SW_T0.get() {
        let sw_dur = if quality { 190.0 } else { 115.0 };
        let sp = (st0.elapsed().as_secs_f32() * 1000.0 / sw_dur).clamp(0.0, 1.0);
        let inv = 1.0 - sp;
        let se = 1.0 - inv * inv * inv;
        card_dx = TV_SW_DIR.get() as f32 * (1.0 - se) * sf(38.0);
        sw_alpha = 0.30 + 0.70 * se;
    }
    (eased, strip_dy, card_scale, card_dy, card_dx, (card_p * sw_alpha).clamp(0.0, 1.0))
}

/// Transform a Task View rect around monitor center `(cx, cy)` using scale + offsets.
fn tv_xform_rect(r: RECT, cx: f32, cy: f32, scale: f32, dx: f32, dy: f32) -> RECT {
    let map_x = |x: i32| (cx + (x as f32 - cx) * scale + dx).round() as i32;
    let map_y = |y: i32| (cy + (y as f32 - cy) * scale + dy).round() as i32;
    RECT {
        left: map_x(r.left),
        top: map_y(r.top),
        right: map_x(r.right),
        bottom: map_y(r.bottom),
    }
}

/// Update all Task View DWM thumbnail rects & opacities to match the current animation frame.
fn tv_sync_thumbs() {
    if OV_MODE.get() != OV_TV {
        return;
    }
    let rc = OV_RC.get();
    let wi = rc.right - rc.left;
    let hi = rc.bottom - rc.top;
    let (cx, cy) = (wi as f32 * 0.5, hi as f32 * 0.5);
    let (bg_p, strip_dy, _, _, _, _) = tv_anim_params(0);
    let bg_alpha = (bg_p * 255.0).round().clamp(0.0, 255.0) as u8;

    let desk_src = tv_desktop_source();
    let mut ds = RECT::default();
    if !desk_src.0.is_null() {
        let _ = unsafe { GetWindowRect(desk_src, &mut ds) };
    }
    let src = ov_rc(rc.left - ds.left, rc.top - ds.top, rc.right - ds.left, rc.bottom - ds.top);

    let bg_th = OV_BG_TH.get();
    if bg_th != 0 {
        let dst = ov_rc(0, 0, wi, hi);
        ov_thumb_props_alpha(bg_th, dst, Some(&src), false, true, bg_alpha);
    }

    let lim = VD_COUNT.get().min(VD_MAX).max(0) as usize;
    let strip_sc = 0.96 + 0.04 * bg_p;
    for k in 0..lim {
        let th_k = OV_DK_TH.borrow()[k];
        if th_k == 0 {
            continue;
        }
        let mut d = OV_DK.borrow()[k];
        d.left += s(6.0);
        d.top += s(6.0);
        d.right -= s(6.0);
        d.bottom -= s(30.0);
        let ad = tv_xform_rect(d, cx, d.top as f32, strip_sc, 0.0, strip_dy);
        ov_thumb_props_alpha(th_k, ad, Some(&src), false, true, bg_alpha);
    }

    let items = OV_ITEMS.borrow();
    for (i, it) in items.iter().enumerate() {
        if it.th == 0 {
            continue;
        }
        let (_, _, sc, dy, dx, af) = tv_anim_params(i);
        let a = (af * 255.0).round().clamp(0.0, 255.0) as u8;
        let td = tv_xform_rect(it.thumb, cx, cy, sc, dx, dy);
        ov_thumb_props_alpha(it.th, td, None, true, true, a);
    }
}

/// Start or update the Task View enter/exit/desktop-switch animation timer.
fn tv_anim_kick() {
    let tk = TK_MSG.get();
    if tk.0.is_null() {
        return;
    }
    sw_boost_set(true);
    aether_core::anim::beat(tk, TKT_TVANIM as usize);
}

/// Advance Task View enter/exit/desktop-switch animation one frame.
fn tv_anim_tick() {
    if OV_MODE.get() != OV_TV {
        sw_boost_set(false);
        return;
    }
    let quality = aether_core::anim::preset() == aether_core::anim::AnimPreset::Quality;
    let mut keep_going = false;

    let phase = TV_PHASE.get();
    if phase == 1 || phase == 2 {
        let dur = if phase == 1 {
            if quality { 235.0 } else { 130.0 }
        } else if quality {
            165.0
        } else {
            95.0
        };
        let elapsed = TV_ANIM_T0.get().map_or(dur, |t0| t0.elapsed().as_secs_f32() * 1000.0);
        let t = (elapsed / dur).clamp(0.0, 1.0);
        let from = TV_ANIM_FROM.get();
        let target = if phase == 1 { 1.0 } else { 0.0 };
        let p = from + (target - from) * t;
        TV_ANIM_P.set(p);
        if t < 1.0 {
            keep_going = true;
        } else {
            TV_PHASE.set(0);
            TV_ANIM_T0.set(None);
            if phase == 2 {
                let target_win = TV_CLOSE_ACTIVATE.get();
                TV_CLOSE_ACTIVATE.set(None);
                tv_finish_close(target_win);
                return;
            }
        }
    }

    if let Some(st0) = TV_SW_T0.get() {
        let sw_dur = if quality { 190.0 } else { 115.0 };
        if st0.elapsed().as_secs_f32() * 1000.0 < sw_dur {
            keep_going = true;
        } else {
            TV_SW_T0.set(None);
            TV_SW_DIR.set(0);
        }
    }

    tv_sync_thumbs();
    ov_render();

    if keep_going {
        tv_anim_kick();
    } else {
        sw_boost_set(false);
    }
}

/// registers and places the window thumbnails; in Task View the desktop thumbnails too.
fn ov_thumbs() {
    let th = OV_TH.get();
    if th.0.is_null() {
        return;
    }
    let n = OV_ITEMS.borrow().len();
    for i in 0..n {
        let (h, thumb, mut th_i, grp) = {
            let items = OV_ITEMS.borrow();
            let it = &items[i];
            (it.h, it.thumb, it.th, if it.gn > 0 { Some(*it) } else { None })
        };
        // Icon and list styles have no preview area; cards rolled out of the panel need no live preview.
        let hidden = OV_MODE.get() == OV_SWITCH
            && (thumb.right <= thumb.left || thumb.bottom <= 0 || thumb.right <= 0 || {
                let rc = OV_RC.get();
                thumb.top >= rc.bottom - rc.top || thumb.left >= rc.right - rc.left
            });
        // A snap group's card: one thumbnail per member, where it is snapped.
        if let Some(it) = grp {
            OV_ITEMS.borrow_mut()[i].live = !hidden;
            for k in 0..it.gn as usize {
                let mut t = if k == 0 { it.th } else { it.gth[k] };
                if hidden {
                    if t != 0 {
                        ov_thumb_props(t, thumb, None, false, false);
                    }
                    continue;
                }
                if t == 0 {
                    match unsafe { DwmRegisterThumbnail(th, it.gh[k]) } {
                        Ok(v) => t = v,
                        Err(_) => continue,
                    }
                    let mut items = OV_ITEMS.borrow_mut();
                    if k == 0 {
                        items[i].th = t;
                    } else {
                        items[i].gth[k] = t;
                    }
                }
                let a = ((SW_ALPHA.get() as f32 * it.dim) as u8).max(1);
                ov_thumb_props_alpha(t, sw_view_rect(sw_member_rect(&it, k)), None, true, true, a);
            }
            continue;
        }
        // Task View: a minimized window keeps its large icon (drawn by ov_render). Alt+Tab: it gets a DWM thumbnail,
        // like in Windows (which can be empty when the program keeps no picture).
        if OV_MODE.get() != OV_SWITCH && unsafe { IsIconic(h) }.as_bool() {
            continue;
        }
        if hidden {
            if th_i != 0 {
                ov_thumb_props(th_i, thumb, None, false, false);
            }
            OV_ITEMS.borrow_mut()[i].live = false;
            continue;
        }
        if th_i == 0 {
            match unsafe { DwmRegisterThumbnail(th, h) } {
                Ok(v) => th_i = v,
                Err(_) => {
                    OV_ITEMS.borrow_mut()[i].th = 0;
                    continue;
                }
            }
            OV_ITEMS.borrow_mut()[i].th = th_i;
        }
        if OV_MODE.get() == OV_SWITCH {
            let dim = OV_ITEMS.borrow()[i].dim;
            // Never 0: that hides the preview, and the fade (`sw_thumb_alpha`) only changes the opacity afterwards.
            let a = ((SW_ALPHA.get() as f32 * dim) as u8).max(1);
            ov_thumb_props_alpha(th_i, sw_view_rect(thumb), None, true, true, a);
            OV_ITEMS.borrow_mut()[i].live = a > 0;
        } else {
            ov_thumb_props(th_i, thumb, None, true, true);
        }
    }
    if OV_MODE.get() != OV_TV {
        return;
    }
    let desk = tv_desktop_source();
    let bg = OV_BG.get();
    if desk.0.is_null() || bg.0.is_null() {
        return;
    }
    let mut ds = RECT::default();
    let _ = unsafe { GetWindowRect(desk, &mut ds) };
    let rc = OV_RC.get();
    let src = ov_rc(rc.left - ds.left, rc.top - ds.top, rc.right - ds.left, rc.bottom - ds.top);
    let lim = VD_COUNT.get().min(VD_MAX).max(0) as usize;
    for k in 0..lim {
        let mut th_k = OV_DK_TH.borrow()[k];
        if th_k == 0 {
            // Register per-desktop live wallpaper preview on OV_BG so OV_UI can paint crisp
            // scaled mini-window previews + app icons cleanly ON TOP of each desktop wallpaper!
            match unsafe { DwmRegisterThumbnail(bg, desk) } {
                Ok(v) => th_k = v,
                Err(_) => {
                    OV_DK_TH.borrow_mut()[k] = 0;
                    continue;
                }
            }
            OV_DK_TH.borrow_mut()[k] = th_k;
        }
        let mut d = OV_DK.borrow()[k];
        d.left += s(6.0);
        d.top += s(6.0);
        d.right -= s(6.0);
        d.bottom -= s(30.0);
        ov_thumb_props(th_k, d, Some(&src), false, true);
    }
    tv_sync_thumbs();
}

/// the X button's area (the card's top right corner).
fn ov_close_rect(card: &RECT) -> RECT {
    ov_rc(card.right - s(32.0), card.top + s(5.0), card.right - s(6.0), card.top + s(29.0))
}

/// A card's title (u16 with NUL) as a String.
fn ov_title(t: &[u16; 128]) -> String {
    let end = t.iter().position(|&c| c == 0).unwrap_or(t.len());
    String::from_utf16_lossy(&t[..end])
}

/// A rounded box with one radius.
fn ov_rr(l: f32, t: f32, r: f32, b: f32, rad: f32) -> D2D1_ROUNDED_RECT {
    super::core_c1::shaped(D2D1_ROUNDED_RECT { rect: rf(l, t, r, b), radiusX: rad, radiusY: rad })
}

/// `DrawRoundedRectangle` with the brush `BR` (its color was set with `set_color`).
fn ov_outline(rr: &D2D1_ROUNDED_RECT, width: f32) {
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let brush: &ID2D1Brush = br;
        unsafe { rt.DrawRoundedRectangle(rr, brush, width, None::<&ID2D1StrokeStyle>) };
    }
}

/// An empty HWND.
fn ov_null() -> HWND {
    HWND(std::ptr::null_mut())
}

/// draws the overlay into a DIB and shows it with `layer_present`.
fn ov_render() {
    if OV_MODE.get() == OV_SWITCH {
        ov_render_switch();
        return;
    }
    let ui = OV_UI.get();
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    if ui.0.is_null() {
        return;
    }
    let rc = OV_RC.get();
    let wi = rc.right - rc.left;
    let hi = rc.bottom - rc.top;
    let (wf, hf) = (wi as f32, hi as f32);
    ensure_mem(wi, hi);
    let brc = RECT { left: 0, top: 0, right: wi, bottom: hi };
    if unsafe { rt.BindDC(MEMDC.get(), &brc) }.is_err() {
        return;
    }
    // SAFETY: rt is a valid Direct2D target; BindDC succeeded above.
    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
    }
    let light = LIGHT.get();
    let c = *PALETTE.borrow();
    let panel = if light { rgba(243, 243, 243, 0.97) } else { rgba(32, 32, 32, 0.95) };
    let hot = if light { rgba(0, 0, 0, 0.06) } else { rgba(255, 255, 255, 0.08) };
    let mode = OV_MODE.get();
    let sel = OV_SEL.get();
    let hot_i = OV_HOT.get();
    let (cx, cy) = (wf * 0.5, hf * 0.5);
    let (tv_bg_p, tv_strip_dy, _, _, _, _) = if mode == OV_TV {
        tv_anim_params(0)
    } else {
        (1.0, 0.0, 1.0, 0.0, 0.0, 1.0)
    };
    if mode == OV_TV {
        let bg_fill = if OV_BG_TH.get() != 0 {
            if light { rgba(235, 238, 246, 0.50) } else { rgba(8, 10, 16, 0.54) }
        } else {
            panel
        };
        fill_rr(0.0, 0.0, wf, hf, 0.0, bg_fill, 1.0);
        let cnt = VD_COUNT.get();
        let nd = if cnt < VD_MAX { cnt + 1 } else { cnt };
        let dk_hot = OV_DK_HOT.get();
        let dk_hot_x = OV_DK_HOT_X.get();
        let cur = VD_CUR.get();
        let strip_sc = 0.96 + 0.04 * tv_bg_p;

        // Snapshot all virtual desktop windows once so each desktop preview card displays
        // real proportional mini-window silhouettes + app icons over its live wallpaper!
        let vd_snap: Vec<(i32, HWND, RECT, i32)> = {
            let vd = VD.borrow();
            let n = VD_N.get().clamp(0, VD_WINS) as usize;
            let mut v = Vec::new();
            for i in 0..n {
                let e = vd[i];
                if !e.h.0.is_null() && unsafe { IsWindow(Some(e.h)) }.as_bool() && !unsafe { IsIconic(e.h) }.as_bool() {
                    let mut wr = RECT::default();
                    if unsafe { GetWindowRect(e.h, &mut wr) }.is_ok()
                        && (wr.right - wr.left) >= 60
                        && (wr.bottom - wr.top) >= 40
                    {
                        v.push((e.d, e.h, wr, ov_app_of(e.h)));
                    }
                }
            }
            v
        };

        for k in 0..nd.max(0) as usize {
            let raw_r = OV_DK.borrow()[k];
            let r = tv_xform_rect(raw_r, cx, raw_r.top as f32, strip_sc, 0.0, tv_strip_dy);
            let is_new = k as i32 == cnt;
            let is_cur = !is_new && k as i32 == cur;
            let is_hot = k as i32 == dk_hot;
            let fill = if is_hot {
                if light { rgba(255, 255, 255, 0.96) } else { rgba(52, 56, 68, 0.95) }
            } else if is_cur {
                if light { rgba(250, 252, 255, 0.96) } else { rgba(38, 42, 54, 0.96) }
            } else {
                if light { rgba(242, 244, 248, 0.88) } else { rgba(28, 30, 38, 0.90) }
            };
            fill_rr(
                r.left as f32,
                r.top as f32,
                r.right as f32,
                r.bottom as f32,
                sf(11.0),
                fill,
                if is_new { 0.82 } else { 1.0 },
            );

            if !is_new {
                // Live desktop wallpaper portal: clear OV_UI alpha inside preview rect so OV_BG's
                // live desktop/Wallpaper Engine thumbnail shines crisply at full brightness!
                let pv_l = r.left as f32 + sf(6.0);
                let pv_t = r.top as f32 + sf(6.0);
                let pv_r = r.right as f32 - sf(6.0);
                let pv_b = r.bottom as f32 - sf(30.0);
                let pv_w = (pv_r - pv_l).max(1.0);
                let pv_h = (pv_b - pv_t).max(1.0);
                if OV_DK_TH.borrow()[k] != 0 {
                    unsafe {
                        rt.PushAxisAlignedClip(
                            &rf(pv_l, pv_t, pv_r, pv_b),
                            windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED,
                        );
                        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
                        rt.PopAxisAlignedClip();
                    }
                } else {
                    let fallback_bg = if light { rgba(215, 224, 240, 0.92) } else { rgba(20, 24, 34, 0.92) };
                    fill_rr(pv_l, pv_t, pv_r, pv_b, sf(6.0), fallback_bg, 1.0);
                }

                // Draw scaled proportional mini-window previews + real app icons for desktop `k`!
                let mut desk_win_cnt = 0usize;
                let mon_w = (rc.right - rc.left).max(1) as f32;
                let mon_h = (rc.bottom - rc.top).max(1) as f32;
                unsafe {
                    rt.PushAxisAlignedClip(
                        &rf(pv_l, pv_t, pv_r, pv_b),
                        windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );
                }
                for &(wd, _wh, wr, app_i) in vd_snap.iter().rev() {
                    if wd != k as i32 {
                        continue;
                    }
                    desk_win_cnt += 1;
                    if desk_win_cnt > 8 {
                        continue;
                    }
                    let fx0 = ((wr.left - rc.left) as f32 / mon_w).clamp(0.0, 0.92);
                    let fy0 = ((wr.top - rc.top) as f32 / mon_h).clamp(0.0, 0.88);
                    // Not clamp(): it panics when the minimum is above the maximum, which happens for windows at
                    // the right or bottom edge and on a monitor further right or down.
                    let fx1 = ((wr.right - rc.left) as f32 / mon_w).max(fx0 + 0.14).min(1.0);
                    let fy1 = ((wr.bottom - rc.top) as f32 / mon_h).max(fy0 + 0.16).min(1.0);
                    let ml = pv_l + fx0 * pv_w;
                    let mt = pv_t + fy0 * pv_h;
                    let mr = pv_l + fx1 * pv_w;
                    let mb = pv_t + fy1 * pv_h;
                    let win_bg = if light { rgba(248, 250, 255, 0.90) } else { rgba(30, 34, 46, 0.88) };
                    let bar_bg = if light { rgba(226, 232, 244, 0.95) } else { rgba(48, 54, 72, 0.94) };
                    let rim = if light { rgba(0, 0, 0, 0.18) } else { rgba(255, 255, 255, 0.24) };
                    fill_rr(ml, mt, mr, mb, sf(3.0), win_bg, 1.0);
                    fill_rr(ml, mt, mr, (mt + sf(4.5)).min(mb), sf(2.0), bar_bg, 1.0);
                    set_color(rim, 1.0);
                    ov_outline(&ov_rr(ml + 0.5, mt + 0.5, mr - 0.5, mb - 0.5, sf(3.0)), 1.0);
                    if app_i >= 0 {
                        let isz = ((mr - ml).min(mb - mt) * 0.44).clamp(sf(10.0), sf(18.0));
                        if let Some(app) = APPS.borrow_mut().get_mut(app_i as usize) {
                            draw_icon_at(
                                &mut app.icon,
                                (ml + mr - isz) * 0.5,
                                (mt + sf(3.5) + mb - isz) * 0.5,
                                isz,
                                0.96,
                            );
                        }
                    }
                }
                // Mini taskbar hint strip at bottom of desktop preview
                fill_rr(
                    pv_l + pv_w * 0.24,
                    pv_b - sf(4.5),
                    pv_r - pv_w * 0.24,
                    pv_b - sf(1.5),
                    sf(1.5),
                    if light { rgba(255, 255, 255, 0.72) } else { rgba(255, 255, 255, 0.32) },
                    1.0,
                );
                unsafe { rt.PopAxisAlignedClip() };

                // Subtle inner preview frame rim
                let pv_rim = if is_cur { c.accent } else if light { rgba(0, 0, 0, 0.14) } else { rgba(255, 255, 255, 0.16) };
                set_color(pv_rim, if is_cur { 0.85 } else { 1.0 });
                ov_outline(&ov_rr(pv_l + 0.5, pv_t + 0.5, pv_r - 0.5, pv_b - 0.5, sf(5.0)), 1.0);

                // Active desktop glowing accent ring
                if is_cur {
                    let rr = ov_rr(
                        r.left as f32 + 1.0,
                        r.top as f32 + 1.0,
                        r.right as f32 - 1.0,
                        r.bottom as f32 - 1.0,
                        sf(11.0),
                    );
                    set_color(c.accent, 1.0);
                    ov_outline(&rr, sf(2.2));
                } else if is_hot {
                    let rr = ov_rr(
                        r.left as f32 + 1.0,
                        r.top as f32 + 1.0,
                        r.right as f32 - 1.0,
                        r.bottom as f32 - 1.0,
                        sf(11.0),
                    );
                    set_color(c.line, 1.0);
                    ov_outline(&rr, sf(1.2));
                }

                if TV_RENAME_IDX.get() == k as i32 {
                    let bx_l = r.left as f32 + sf(8.0);
                    let bx_t = r.bottom as f32 - sf(27.0);
                    let bx_r = r.right as f32 - sf(8.0);
                    let bx_b = r.bottom as f32 - sf(5.0);
                    fill_rr(bx_l, bx_t, bx_r, bx_b, sf(5.0), if light { rgba(255, 255, 255, 0.96) } else { rgba(20, 24, 38, 0.96) }, 1.0);
                    let rrb = ov_rr(bx_l + 0.5, bx_t + 0.5, bx_r - 0.5, bx_b - 0.5, sf(5.0));
                    set_color(c.accent, 1.0);
                    ov_outline(&rrb, sf(1.5));
                    let edit_txt = format!("{}|", TV_RENAME_BUF.borrow());
                    text(
                        crate::lang::keep(&edit_txt),
                        TF_S.borrow().as_ref(),
                        bx_l + sf(6.0),
                        bx_t,
                        bx_r - sf(6.0),
                        bx_b,
                        c.text,
                        1.0,
                    );
                } else {
                    let base_name = super::tasks_ui::vd_name(k as i32);
                    let label = if desk_win_cnt > 0 {
                        format!("{base_name} \u{00B7} {desk_win_cnt}")
                    } else {
                        base_name
                    };
                    let tf_label = if is_cur { TF_SS.borrow() } else { TF_SC.borrow() };
                    text(
                        &label,
                        tf_label.as_ref(),
                        r.left as f32 + sf(10.0),
                        r.bottom as f32 - sf(28.0),
                        r.right as f32 - if is_hot && cnt > 1 { sf(28.0) } else { sf(10.0) },
                        r.bottom as f32 - sf(4.0),
                        if is_cur { c.accent } else { c.text },
                        1.0,
                    );
                }
                if is_hot && cnt > 1 {
                    let xb_l = r.right as f32 - sf(25.0);
                    let xb_t = r.bottom as f32 - sf(25.0);
                    if dk_hot_x {
                        fill_rr(xb_l, xb_t, xb_l + sf(20.0), xb_t + sf(20.0), sf(6.0), rgba(196, 43, 28, 0.92), 1.0);
                    }
                    glyph(
                        0xE711,
                        TF_GLYPH_SM.borrow().as_ref(),
                        xb_l + sf(10.0),
                        xb_t + sf(10.0),
                        sf(9.0),
                        if dk_hot_x { rgba(255, 255, 255, 1.0) } else { c.sub },
                        1.0,
                    );
                }
            } else {
                let rr = ov_rr(
                    r.left as f32 + 1.0,
                    r.top as f32 + 1.0,
                    r.right as f32 - 1.0,
                    r.bottom as f32 - 1.0,
                    sf(11.0),
                );
                set_color(if is_hot { c.accent } else { c.line }, 0.8);
                ov_outline(&rr, sf(1.2));
                glyph(
                    0xE710,
                    TF_GLYPH.borrow().as_ref(),
                    (r.left + r.right) as f32 / 2.0,
                    (r.top + r.bottom) as f32 / 2.0 - sf(12.0),
                    sf(18.0),
                    if is_hot { c.accent } else { c.text },
                    1.0,
                );
                text(
                    "New desktop",
                    TF_SC.borrow().as_ref(),
                    r.left as f32,
                    r.bottom as f32 - sf(30.0),
                    r.right as f32,
                    r.bottom as f32 - sf(6.0),
                    c.text,
                    1.0,
                );
            }
        }
        if OV_ITEMS.borrow().is_empty() {
            let col = if light { c.text } else { rgba(255, 255, 255, 0.9) };
            text(
                "No windows on this desktop",
                TF_SC.borrow().as_ref(),
                0.0,
                hf / 2.0 - sf(20.0) + (1.0 - tv_bg_p) * sf(12.0),
                wf,
                hf / 2.0 + sf(20.0) + (1.0 - tv_bg_p) * sf(12.0),
                col,
                tv_bg_p,
            );
        }
    } else {
        fill_rr(0.5, 0.5, wf - 0.5, hf - 0.5, sf(14.0), panel, 1.0);
        let rr = ov_rr(0.5, 0.5, wf - 0.5, hf - 0.5, sf(14.0));
        set_color(c.line, 1.0);
        ov_outline(&rr, 1.0);
    }
    let items_n = OV_ITEMS.borrow().len();
    for i in 0..items_n {
        let it = OV_ITEMS.borrow()[i];
        let (cr, trc, af) = if mode == OV_TV {
            let (_, _, sc, dy, dx, a) = tv_anim_params(i);
            (
                tv_xform_rect(it.card, cx, cy, sc, dx, dy),
                tv_xform_rect(it.thumb, cx, cy, sc, dx, dy),
                a,
            )
        } else {
            (it.card, it.thumb, 1.0)
        };
        if af <= 0.01 {
            continue;
        }
        let is_sel = i as i32 == sel;
        let hv = i as i32 == hot_i;
        // Alt+Tab: the selection is a light fill + a neutral ring; Task View uses the accent.
        let sw = mode == OV_SWITCH;
        if mode == OV_TV {
            let mul = (if is_sel || hv { 1.0 } else { 0.92 }) * af;
            fill_rr(cr.left as f32, cr.top as f32, cr.right as f32, cr.bottom as f32, sf(10.0), panel, mul);
        }
        if is_sel || hv {
            let fill = if is_sel && !sw { c.accent_soft } else { hot };
            fill_rr(cr.left as f32, cr.top as f32, cr.right as f32, cr.bottom as f32, sf(10.0), fill, af);
        }
        if is_sel {
            let inset = if sw { sf(1.5) } else { 1.0 };
            let rr = ov_rr(
                cr.left as f32 + inset,
                cr.top as f32 + inset,
                cr.right as f32 - inset,
                cr.bottom as f32 - inset,
                sf(10.0),
            );
            let col = if sw {
                if light { rgba(0, 0, 0, 0.85) } else { rgba(255, 255, 255, 0.92) }
            } else {
                c.accent
            };
            set_color(col, af);
            ov_outline(&rr, if sw { sf(3.0) } else { sf(2.0) });
        }
        let mut tx = cr.left as f32 + sf(10.0);
        if it.app >= 0 {
            if let Some(app) = APPS.borrow_mut().get_mut(it.app as usize) {
                draw_icon_at(&mut app.icon, tx, cr.top as f32 + sf(9.0), sf(16.0), af);
            }
            tx += sf(22.0);
        }
        let tr = if mode == OV_TV && hv { cr.right as f32 - sf(34.0) } else { cr.right as f32 - sf(10.0) };
        let title = ov_title(&it.title);
        text(
            &title,
            TF_S.borrow().as_ref(),
            tx,
            cr.top as f32 + sf(4.0),
            tr,
            cr.top as f32 + sf(30.0),
            c.text,
            af,
        );
        if mode == OV_TV && hv {
            let x = ov_close_rect(&cr);
            let hx = OV_HOT_X.get();
            if hx {
                fill_rr(x.left as f32, x.top as f32, x.right as f32, x.bottom as f32, sf(5.0), rgba(196, 43, 28, 1.0), af);
            }
            let gc = if hx { rgba(255, 255, 255, 1.0) } else { c.text };
            glyph(
                0xE711,
                TF_GLYPH_SM.borrow().as_ref(),
                (x.left + x.right) as f32 / 2.0,
                (x.top + x.bottom) as f32 / 2.0,
                sf(10.0),
                gc,
                af,
            );
        }
        // Minimized or without a thumbnail: a large icon.
        if it.th == 0 {
            let t = trc;
            fill_rr(t.left as f32, t.top as f32, t.right as f32, t.bottom as f32, sf(6.0), hot, af);
            let sz = sf(48.0);
            if it.app >= 0 {
                if let Some(app) = APPS.borrow_mut().get_mut(it.app as usize) {
                    draw_icon_at(
                        &mut app.icon,
                        ((t.left + t.right) as f32 - sz) / 2.0,
                        ((t.top + t.bottom) as f32 - sz) / 2.0,
                        sz,
                        af,
                    );
                }
            }
        }
    }
    let _ = unsafe { rt.EndDraw(None, None) };
    let ui_alpha = if mode == OV_TV {
        (tv_bg_p * 255.0).round().clamp(0.0, 255.0) as u8
    } else {
        255
    };
    layer_present(ui, &rc, ui_alpha);
}

/// an overlay window (WS_POPUP) as large as the overlay's area.
fn ov_make_wnd(ex: WINDOW_EX_STYLE) -> HWND {
    let rc = OV_RC.get();
    unsafe {
        CreateWindowExW(
            ex | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("AetherRSTasks"),
            w!(""),
            WS_POPUP,
            rc.left,
            rc.top,
            rc.right - rc.left,
            rc.bottom - rc.top,
            None,
            None,
            Some(HI.get()),
            None,
        )
    }
    .unwrap_or_default()
}

/// A panel on its way out: nothing else refers to it, clicks go through it.
static SW_OUT: SyncCell<Cell<(HWND, Option<Instant>)>> = SyncCell::new(Cell::new((HWND(std::ptr::null_mut()), None)));
const TKT_SWOUT: i32 = 8;
const SW_OUT_MS: f32 = 110.0;

fn sw_leave(h: HWND) {
    let (old, _) = SW_OUT.replace((ov_null(), None));
    if !old.0.is_null() {
        let _ = unsafe { DestroyWindow(old) };
    }
    if h.0.is_null() {
        return;
    }
    SW_OUT.set((h, Some(Instant::now())));
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex | WS_EX_TRANSPARENT.0 as isize);
    }
    sw_out_tick();
}

fn sw_out_tick() {
    let (h, Some(t0)) = SW_OUT.get() else { return };
    let p = t0.elapsed().as_secs_f32() * 1000.0 / aether_core::anim::scale_ms(SW_OUT_MS).max(1.0);
    if p >= 1.0 {
        sw_leave(ov_null());
        return;
    }
    aether_core::anim::beat(TK_MSG.get(), TKT_SWOUT as usize);
    let bf = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: (255.0 * (1.0 - p)) as u8,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    // SAFETY: only the opacity of our own layered window changes; its picture stays.
    let _ = unsafe { UpdateLayeredWindow(h, None, None, None, None, None, COLORREF(0), Some(&bf), ULW_ALPHA) };
}

/// closes Alt+Tab / Task View and frees everything it used.
fn ov_close() {
    let tk = TK_MSG.get();
    if !tk.0.is_null() {
        unsafe {
            let _ = KillTimer(Some(tk), TKT_SWSHOW as usize);
            aether_core::anim::beat_end(tk, TKT_SWFADE as usize);
            aether_core::anim::beat_end(tk, TKT_SWGLIDE as usize);
            let _ = KillTimer(Some(tk), TKT_TVREBUILD as usize);
            aether_core::anim::beat_end(tk, TKT_TVANIM as usize);
        }
    }
    SW_FADE_T0.set(None);
    TV_PHASE.set(0);
    TV_RENAME_IDX.set(-1);
    TV_ANIM_T0.set(None);
    TV_ANIM_P.set(1.0);
    TV_CLOSE_ACTIVATE.set(None);
    TV_SW_T0.set(None);
    TV_SW_DIR.set(0);
    sw_boost_set(false);
    SW_ALPHA.set(255);
    SW_ENTER.set(1.0);
    SW_ROLL.set(None);
    SW_GLIDE.set(None);
    sw_blur_drop();
    if OV_MODE.get() == OV_NONE {
        return;
    }
    // Icon and list panels fade out; panels with live previews leave at once, because Windows draws those previews.
    let fades = OV_MODE.get() == OV_SWITCH
        && OV_SHOWN.get()
        && matches!(ALT_STYLE.get(), alt::STYLE_ICONS | alt::STYLE_LIST)
        && ALT_ANIM.get() != alt::ANIM_NONE
        && aether_core::anim::is_enabled();
    ov_unthumb();
    let bgth = OV_BG_TH.get();
    if bgth != 0 {
        let _ = unsafe { DwmUnregisterThumbnail(bgth) };
        OV_BG_TH.set(0);
    }
    OV_MODE.set(OV_NONE);
    OV_ITEMS.borrow_mut().clear();
    SW_MEMBERS.borrow_mut().clear();
    OV_SHOWN.set(false);
    OV_TRACK.set(false);
    OV_HOT.set(-1);
    OV_DK_HOT.set(-1);
    let ws = [OV_TH.get(), OV_UI.get(), OV_BG.get()];
    OV_TH.set(ov_null());
    OV_UI.set(ov_null());
    OV_BG.set(ov_null());
    let keep = if fades { ws[1] } else { ov_null() };
    sw_leave(keep);
    for w in ws {
        if !w.0.is_null() && w != keep {
            let _ = unsafe { DestroyWindow(w) };
        }
    }
    release_mem(); // the DIB as large as the screen isn't kept; the dock makes its small one again when it draws
    trim_soon();
}

/// A key press for `SendInput`.
fn ov_key_input(vk: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: W12_KBSIG,
            },
        },
    }
}

// ---------------------------------------------------------------- Alt+Tab

/// makes the Alt+Tab window and shows it.
fn sw_show() {
    super::desk_menu_ui::desk_menu_close();
    panel_close();
    if OV_MODE.get() != OV_SWITCH || OV_SHOWN.get() {
        return;
    }
    let first = {
        let items = OV_ITEMS.borrow();
        match items.first() {
            Some(it) => it.h,
            None => return,
        }
    };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(first, MONITOR_DEFAULTTOPRIMARY), &mut mi);
    }
    let m = mi.rcMonitor;
    SW_POS.set(OV_SEL.get().max(0) as f32);
    OV_RC.set(sw_panel_rect(m));
    // The background is blurred before the overlay window exists, while nothing covers the screen below the panel.
    sw_blur_capture(OV_RC.get());
    let ui = ov_make_wnd(WS_EX_LAYERED | WS_EX_NOACTIVATE);
    let th = ov_make_wnd(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE);
    OV_UI.set(ui);
    OV_TH.set(th);
    if ui.0.is_null() || th.0.is_null() {
        ov_close();
        at_reset_sticky();
        return;
    }
    OV_SHOWN.set(true);
    sw_load_icons(); // a large icon per item (cache SW_ICONS) for windows without a thumbnail
    // Fade-in: starts at alpha 0 and rises with `TKT_SWFADE`. Without the timer it appears at once.
    let anim = alt::anim_for(ALT_STYLE.get(), ALT_ANIM.get());
    let animate = aether_core::anim::is_enabled() && anim != alt::ANIM_NONE;
    SW_ALPHA.set(if animate { 0 } else { 255 });
    SW_ENTER.set(if animate { 0.0 } else { 1.0 });
    if ALT_STYLE.get() != alt::STYLE_PREVIEWS {
        ov_thumbs(); // first, so no placeholder icon is drawn under a dimmed preview
    }
    ov_render();
    ov_thumbs(); // DWM thumbnails above the panel (OV_TH); their opacity follows the panel's fade
    sw_thumb_alpha(SW_ALPHA.get());
    unsafe {
        let _ = ShowWindow(ui, SW_SHOWNA);
        let _ = ShowWindow(th, SW_SHOWNA);
        let _ = SetWindowPos(th, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    if !animate {
        return;
    }
    SW_FADE_T0.set(Some(Instant::now()));
    sw_boost_set(true);
    aether_core::anim::beat(TK_MSG.get(), TKT_SWFADE as usize);
}

/// One step of the Alt+Tab fade-in (`TKT_SWFADE`): the alpha follows the time (cubic ease-out), at the screen's
/// refresh rate.
fn sw_fade_tick() {
    if !OV_SHOWN.get() || OV_MODE.get() != OV_SWITCH {
        SW_FADE_T0.set(None);
        if SW_GLIDE.get().is_none() {
            sw_boost_set(false);
        }
        return;
    }
    let ui = OV_UI.get();
    if ui.0.is_null() {
        return;
    }
    let anim = alt::anim_for(ALT_STYLE.get(), ALT_ANIM.get());
    let base_ms = if anim == alt::ANIM_FADE { SW_FADE_MS } else { SW_MOVE_MS };
    let dur = aether_core::anim::scale_ms(base_ms as f32).max(1.0);
    let elapsed_ms = SW_FADE_T0.get().map_or(dur, |t0| t0.elapsed().as_secs_f32() * 1000.0);
    let p = (elapsed_ms / dur).clamp(0.0, 1.0);
    let e = aether_core::anim::ease_out_cubic(p);
    // Moving styles are opaque early, so the movement itself is what you see.
    let a = (255.0 * if anim == alt::ANIM_FADE { e } else { (e * 1.35).min(1.0) }).round() as u8;
    SW_ALPHA.set(a);
    SW_ENTER.set(e);
    if anim == alt::ANIM_ZOOM {
        ov_render();
        ov_thumbs();
    } else {
        layer_present(ui, &sw_present_rc(), a);
        if anim == alt::ANIM_SLIDE {
            sw_thumbs_follow();
        }
    }
    sw_thumb_alpha(a);
    if p < 1.0 {
        aether_core::anim::beat(TK_MSG.get(), TKT_SWFADE as usize);
    } else {
        SW_FADE_T0.set(None);
        if SW_GLIDE.get().is_none() && SW_ROLL.get().is_none() {
            sw_boost_set(false);
        }
    }
}

/// moves the Alt+Tab selection (`dir` = +1 / -1). `kb` = by keyboard (shown after 110 ms).
fn sw_step(dir: i32, kb: bool) {
    super::desk_menu_ui::desk_menu_close();
    panel_close();
    let mode = OV_MODE.get();
    if mode == OV_TV {
        // Alt+Tab in Task View: move the selection.
        let n = OV_ITEMS.borrow().len() as i32;
        if n > 0 {
            let cur = OV_SEL.get().max(0);
            OV_SEL.set((cur + dir + n) % n);
            ov_render();
        }
        return;
    }
    if mode != OV_SWITCH {
        // Per window (like Windows): every task window has its own card, also windows without a program. The windows
        // of a snap group (Win+arrow) also share one card, like in Windows 11.
        ov_collect();
        SW_MEMBERS.borrow_mut().clear();
        // Windows arranged side by side are also one card together, in every style.
        sw_group_items();
        if ALT_STYLE.get() == alt::STYLE_ICONS {
            sw_one_per_app();
        }
        let n = OV_ITEMS.borrow().len() as i32;
        if n == 0 {
            at_reset_sticky(); // Ctrl+Alt+Tab without windows: there is no panel, so don't stay in sticky mode
            return;
        }
        OV_MODE.set(OV_SWITCH);
        OV_SHOWN.set(false);
        OV_SEL.set(if n > 1 {
            if dir > 0 { 1 } else { n - 1 }
        } else {
            0
        });
        // A quick Alt+Tab (released within 110 ms) switches without drawing anything; a gesture shows the panel at
        // once.
        if kb {
            unsafe { SetTimer(Some(TK_MSG.get()), TKT_SWSHOW as usize, 110, None) };
        } else {
            sw_show();
        }
        return;
    }
    let n = OV_ITEMS.borrow().len() as i32;
    if n > 0 {
        sw_select((OV_SEL.get() + dir + n) % n);
    }
    if OV_SHOWN.get() {
        ov_render();
    }
}

/// Moves the selection to `to`. When the panel is visible, the highlight glides from the old card (`SW_GLIDE`). The
/// caller draws.
fn sw_select(to: i32) {
    let from = OV_SEL.get();
    OV_SEL.set(to);
    ov_acc_sel_changed();
    if !OV_SHOWN.get() || from == to || from < 0 || to < 0 {
        SW_POS.set(to.max(0) as f32);
        return;
    }
    if alt::scrolls(ALT_STYLE.get()) {
        if aether_core::anim::is_enabled() {
            SW_ROLL.set(Some((SW_POS.get(), to as f32, Instant::now())));
            sw_boost_set(true);
            aether_core::anim::beat(TK_MSG.get(), TKT_SWGLIDE as usize);
        } else {
            SW_POS.set(to as f32);
            sw_place();
            ov_thumbs();
        }
        return;
    }
    let items = OV_ITEMS.borrow();
    if let (Some(a), Some(b)) = (items.get(from as usize), items.get(to as usize)) {
        if aether_core::anim::is_enabled() {
            SW_GLIDE.set(Some(SwGlide { from: a.card, to: b.card, t0: Instant::now() }));
            sw_boost_set(true);
            aether_core::anim::beat(TK_MSG.get(), TKT_SWGLIDE as usize);
        }
    }
}

/// Up/down: goes to the next row in that direction and picks the card whose center X is nearest. Without a row there
/// it wraps around to the other end. With only one row it moves by one card (down = next, up = previous), so that all
/// four arrows always do something. While the panel isn't visible yet (110 ms), the selection still changes and the
/// panel opens with it.
fn sw_vstep(down: bool) {
    if OV_MODE.get() != OV_SWITCH {
        return;
    }
    let cur = OV_SEL.get();
    if alt::scrolls(ALT_STYLE.get()) {
        // One line of cards: up and down step like left and right.
        let n = OV_ITEMS.borrow().len() as i32;
        if n > 0 && cur >= 0 {
            sw_select((cur + if down { 1 } else { n - 1 }) % n);
            if OV_SHOWN.get() {
                ov_render();
            }
        }
        return;
    }
    let pick = {
        let items = OV_ITEMS.borrow();
        let n = items.len();
        if cur < 0 || (cur as usize) >= n {
            return;
        }
        let c = items[cur as usize].card;
        // Vertical distance in the arrow's direction (positive = that way).
        let dy_of = |r: &RECT| if down { r.top - c.top } else { c.top - r.top };
        let mut row = i32::MAX;
        for it in items.iter() {
            let dy = dy_of(&it.card);
            if dy > SW_ROW_TOL && dy < row {
                row = dy;
            }
        }
        // `top` of the target row: the next one, or the last one at the other end (wrap).
        let target_top = if row != i32::MAX {
            Some(if down { c.top + row } else { c.top - row })
        } else {
            let edge = if down {
                items.iter().map(|it| it.card.top).min()
            } else {
                items.iter().map(|it| it.card.top).max()
            };
            edge.filter(|t| (t - c.top).abs() > SW_ROW_TOL)
        };
        match target_top {
            Some(t) => {
                let ccx = c.left + c.right;
                let mut best: Option<(i32, usize)> = None;
                for (i, it) in items.iter().enumerate() {
                    if (it.card.top - t).abs() > SW_ROW_TOL {
                        continue;
                    }
                    let dx = ((it.card.left + it.card.right) - ccx).abs();
                    if best.map_or(true, |(bd, _)| dx < bd) {
                        best = Some((dx, i));
                    }
                }
                best.map(|(_, i)| i)
            }
            // Only one row: up/down work like left/right.
            None => Some(if down { (cur as usize + 1) % n } else { (cur as usize + n - 1) % n }),
        }
    };
    if let Some(i) = pick {
        sw_select(i as i32);
        if OV_SHOWN.get() {
            ov_render();
        }
    }
}

/// One step of the highlight's move (`TKT_SWGLIDE`): draws the panel; the timer is set again until `SW_GLIDE_MS` have
/// passed.
fn sw_glide_tick() {
    if let Some((from, to, t0)) = SW_ROLL.get() {
        if !OV_SHOWN.get() || OV_MODE.get() != OV_SWITCH {
            SW_ROLL.set(None);
            return;
        }
        let ms = aether_core::anim::scale_ms(SW_MOVE_MS as f32).max(1.0);
        let t = t0.elapsed().as_secs_f32() * 1000.0 / ms;
        SW_POS.set(alt::roll(from, to, t));
        if t >= 1.0 {
            SW_ROLL.set(None);
            if SW_FADE_T0.get().is_none() {
                sw_boost_set(false);
            }
        } else {
            aether_core::anim::beat(TK_MSG.get(), TKT_SWGLIDE as usize);
        }
        sw_place();
        ov_thumbs();
        ov_render();
        return;
    }
    let Some(g) = SW_GLIDE.get() else { return };
    if !OV_SHOWN.get() || OV_MODE.get() != OV_SWITCH {
        SW_GLIDE.set(None);
        return;
    }
    let glide_ms = aether_core::anim::scale_ms(SW_GLIDE_MS as f32) as u128;
    if glide_ms == 0 || g.t0.elapsed().as_millis() >= glide_ms {
        SW_GLIDE.set(None);
        if SW_FADE_T0.get().is_none() {
            sw_boost_set(false);
        }
    } else {
        aether_core::anim::beat(TK_MSG.get(), TKT_SWGLIDE as usize);
    }
    ov_render();
}

/// Blurs the background of the Alt+Tab panel: captures the screen under `rc` (the panel's size), makes it 4× smaller,
/// box blur, larger again (bilinear), then multiplies with a rounded rectangle for the corners. The result is in
/// `SW_BLUR` (premultiplied BGRA). Empty on failure.
fn sw_blur_capture(rc: RECT) {
    const DS: usize = 4;
    const BLUR_R: usize = 3;
    sw_blur_drop();
    let w = (rc.right - rc.left).max(1) as usize;
    let h = (rc.bottom - rc.top).max(1) as usize;
    let sw = (w / DS).max(1);
    let sh = (h / DS).max(1);
    let mut small = vec![0u8; sw * sh * 4];
    let mut ok = false;
    // SAFETY: GDI as in `mica_grab`: DC and DIB are freed on every path.
    unsafe {
        let screen = GetDC(None);
        if screen.0.is_null() {
            return;
        }
        let sample = CreateCompatibleDC(Some(screen));
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = sw as i32;
        bi.bmiHeader.biHeight = -(sh as i32); // top-down
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        if let Ok(dib) = CreateDIBSection(Some(screen), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            if !sample.0.is_null() && !bits.is_null() {
                let old = SelectObject(sample, HGDIOBJ(dib.0));
                SetStretchBltMode(sample, HALFTONE);
                ok = StretchBlt(
                    sample,
                    0,
                    0,
                    sw as i32,
                    sh as i32,
                    Some(screen),
                    rc.left,
                    rc.top,
                    w as i32,
                    h as i32,
                    ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0),
                )
                .as_bool();
                if ok {
                    std::ptr::copy_nonoverlapping(bits as *const u8, small.as_mut_ptr(), small.len());
                }
                SelectObject(sample, old);
            }
            let _ = DeleteObject(HGDIOBJ(dib.0));
        }
        if !sample.0.is_null() {
            let _ = DeleteDC(sample);
        }
        ReleaseDC(None, screen);
    }
    if !ok {
        return;
    }
    let mut out = ov_box_blur(&small, sw, sh, BLUR_R);
    out.chunks_exact_mut(4).for_each(|p| p[3] = 255); // GDI leaves this byte empty
    SW_BLUR_SIZE.set((sw as u32, sh as u32));
    *SW_BLUR.borrow_mut() = out;
}

/// Separable box blur (horizontal, then vertical) with a radius of `r` pixels; clamped at the edges. BGRA in and out.
fn ov_box_blur(src: &[u8], w: usize, h: usize, r: usize) -> Vec<u8> {
    let mut tmp = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let x0 = x.saturating_sub(r);
            let x1 = (x + r).min(w - 1);
            let n = (x1 - x0 + 1) as u32;
            for c in 0..4 {
                let s: u32 = (x0..=x1).map(|xx| src[(y * w + xx) * 4 + c] as u32).sum();
                tmp[(y * w + x) * 4 + c] = (s / n) as u8;
            }
        }
    }
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let y0 = y.saturating_sub(r);
        let y1 = (y + r).min(h - 1);
        let n = (y1 - y0 + 1) as u32;
        for x in 0..w {
            for c in 0..4 {
                let s: u32 = (y0..=y1).map(|yy| tmp[(yy * w + x) * 4 + c] as u32).sum();
                out[(y * w + x) * 4 + c] = (s / n) as u8;
            }
        }
    }
    out
}

/// A mouse click picks a window and closes the panel: Alt+Tab goes back to idle (state 1 = Alt still held, 3 = sticky
/// mode).
fn at_reset_active() {
    let mut st = AT_STATE.get();
    if st.state == 1 || st.state == 3 {
        st.state = 0;
        AT_STATE.set(st);
    }
}

/// Sticky mode (state 3) without a visible panel (no windows, Win+Tab, the window couldn't be made): back to idle.
/// Otherwise the hook would swallow every key until Enter/Space/Esc. State 1 (Alt held) is left alone on purpose.
fn at_reset_sticky() {
    let mut st = AT_STATE.get();
    if st.state == 3 {
        st.state = 0;
        AT_STATE.set(st);
    }
}

/// Puts `others` right below `target`, one after the other, without activating them. Safe from any thread; closed or
/// minimized windows are skipped.
fn sw_restack(target: HWND, others: &[HWND]) {
    let mut after = target;
    for &g in others {
        unsafe {
            if !IsWindow(Some(g)).as_bool() || IsIconic(g).as_bool() {
                continue;
            }
            let _ = SetWindowPos(g, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS);
        }
        after = g;
    }
}

/// activates the selection. `alt_vk` != 0 = the Alt held back by the hook has to be released.
fn sw_commit(alt_vk: usize) {
    let mode = OV_MODE.get();
    let sel = OV_SEL.get();
    let (target, group) = {
        let items = OV_ITEMS.borrow();
        if mode == OV_SWITCH && sel >= 0 && (sel as usize) < items.len() {
            let it = items[sel as usize];
            (it.h, it.gh[..it.gn as usize].to_vec())
        } else {
            (ov_null(), Vec::new())
        }
    };
    // A snap group's card: all members come to the front together (like Windows 11); the frontmost one becomes
    // active.
    for &g in group.iter().skip(1).rev() {
        if unsafe { IsWindow(Some(g)) }.as_bool() {
            unsafe {
                // Async: a frozen member must not freeze the shell.
                let _ = SetWindowPos(g, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            }
        }
    }
    if mode == OV_SWITCH {
        ov_close();
    }
    // The unused key 0xE8 first: the program doesn't open its menu bar, and this process may move the focus. Also
    // sent without Alt (sticky mode, Enter/Space), because otherwise Windows refuses the change of focus.
    let pad = [ov_key_input(0xE8, KEYBD_EVENT_FLAGS(0)), ov_key_input(0xE8, KEYEVENTF_KEYUP)];
    unsafe { SendInput(&pad, std::mem::size_of::<INPUT>() as i32) };
    if !target.0.is_null() && unsafe { IsWindow(Some(target)) }.as_bool() {
        activate_window(target);
        // Activating a window of another process is asynchronous and can undo the order above, so that only one
        // member comes to the front. So put the members right below the target now, and again when the activation is
        // done.
        if group.len() > 1 {
            sw_restack(target, &group[1..]);
            let t = target.0 as isize;
            let rest: Vec<isize> = group[1..].iter().map(|g| g.0 as isize).collect();
            std::thread::spawn(move || {
                for ms in [60u64, 180, 400] {
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                    let th = HWND(t as *mut std::ffi::c_void);
                    // Stop when the user has gone to another window.
                    if unsafe { GetForegroundWindow() } != th {
                        break;
                    }
                    let others: Vec<HWND> = rest.iter().map(|&g| HWND(g as *mut std::ffi::c_void)).collect();
                    sw_restack(th, &others);
                }
            });
        }
    }
    if alt_vk != 0 {
        let ext = if alt_vk == VK_RMENU.0 as usize {
            KEYEVENTF_EXTENDEDKEY
        } else {
            KEYBD_EVENT_FLAGS(0)
        };
        unsafe { SendInput(&[ov_key_input(alt_vk as u16, KEYEVENTF_KEYUP | ext)], std::mem::size_of::<INPUT>() as i32) };
    }
}

/// The panel's alpha during the fade-in (0–255). Set by `sw_show` / `sw_fade_tick`, used by `ov_render_switch`.
static SW_ALPHA: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(255));

/// The title of an Alt+Tab card: the window's title (like Windows). An empty one uses the program's name from `APPS`,
/// or the name of its exe when the window isn't in `APPS` (`app` = -1), so that no card is without a name.
fn sw_name(it: &OvItem) -> String {
    let t = ov_title(&it.title);
    if !t.is_empty() {
        return t;
    }
    if let Some(n) = APPS.borrow().get(it.app as usize).map(|a| a.name.clone()) {
        if !n.is_empty() {
            return n;
        }
    }
    ov_exe_stem(it.h)
}

/// The exe name (without extension) of the process that owns window `h`; empty on failure.
fn ov_exe_stem(h: HWND) -> String {
    let mut pid: u32 = 0;
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(h, Some(&mut pid as *mut u32));
    }
    if pid == 0 {
        return String::new();
    }
    let Ok(hproc) = (unsafe {
        windows::Win32::System::Threading::OpenProcess(
            windows::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        )
    }) else {
        return String::new();
    };
    let mut buf = [0u16; 520];
    let mut n: u32 = buf.len() as u32;
    let ok = unsafe {
        windows::Win32::System::Threading::QueryFullProcessImageNameW(
            hproc,
            windows::Win32::System::Threading::PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut n,
        )
    };
    let _ = unsafe { CloseHandle(hproc) };
    if ok.is_err() {
        return String::new();
    }
    std::path::Path::new(&from_wide(&buf))
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The size `(bw, bh)` of the Alt+Tab panel on a screen of `mw` x `mh`. The cards are arranged like in Task View
/// (`ov_layout`) within a part of the screen; `ov_offset` moves cards and thumbnails inside the padding.
fn sw_layout(mw: f32, mh: f32) -> (f32, f32) {
    if ALT_STYLE.get() != alt::STYLE_PREVIEWS {
        let n = OV_ITEMS.borrow().len();
        let (w, h) = alt::panel(ALT_STYLE.get(), n, mw, mh, sf(1.0));
        SW_DIMS.set((mw, w.round(), h.round()));
        sw_place();
        return (w, h);
    }
    let pad = sf(SW_PAD0);
    let (gw, gh) = ov_layout(mw * SW_MAX_W_FRAC - 2.0 * pad, mh * SW_MAX_H_FRAC - 2.0 * pad, sf(SW_THUMB_H0));
    ov_offset(pad.round() as i32, pad.round() as i32);
    (gw + 2.0 * pad, gh + 2.0 * pad)
}

/// Opening move of the panel (0 = just opening, 1 = in place); fade uses `SW_ALPHA` only.
static SW_ENTER: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(1.0));
/// Reel styles: the (fractional) card in the middle, and the roll to a new selection: from, to, start.
static SW_POS: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static SW_ROLL: SyncCell<Cell<Option<(f32, f32, Instant)>>> = SyncCell::new(Cell::new(None));
/// Monitor width and panel size of the current layout (px).
static SW_DIMS: SyncCell<Cell<(f32, f32, f32)>> = SyncCell::new(Cell::new((0.0, 0.0, 0.0)));
/// Length of a slide, zoom or roll.
const SW_MOVE_MS: u32 = 190;

fn sw_panel_rad() -> f32 {
    sf(match ALT_STYLE.get() {
        alt::STYLE_PREVIEWS => SW_PANEL_RAD0,
        alt::STYLE_LIST => 16.0,
        _ => 26.0,
    })
}

/// Where the panel goes on monitor `m`: a reel sits at its edge, everything else in the middle.
fn sw_panel_rect(m: RECT) -> RECT {
    let (mw, mh) = ((m.right - m.left) as f32, (m.bottom - m.top) as f32);
    let (bw, bh) = sw_layout(mw, mh);
    let left = match ALT_STYLE.get() {
        alt::STYLE_SIDE => m.left + s(16.0),
        alt::STYLE_SIDE_RIGHT => m.right - s(16.0) - bw.round() as i32,
        _ => m.left + ((mw - bw) / 2.0) as i32,
    };
    let top = m.top + ((mh - bh) / 2.0) as i32;
    ov_rc(left, top, left + bw.round() as i32, top + bh.round() as i32)
}

/// Put every card where the current position says it goes.
fn sw_place() {
    let style = ALT_STYLE.get();
    let (mw, w, h) = SW_DIMS.get();
    let mut items = OV_ITEMS.borrow_mut();
    let slots = alt::place(style, items.len(), SW_POS.get(), mw, w, h, sf(1.0));
    let px = |r: [f32; 4]| ov_rc(r[0].round() as i32, r[1].round() as i32, r[2].round() as i32, r[3].round() as i32);
    for (it, sl) in items.iter_mut().zip(slots) {
        it.card = px(sl.card);
        it.thumb = px(sl.thumb);
        it.dim = sl.alpha;
    }
}

/// Icon style: one card per app, its most recent window.
fn sw_one_per_app() {
    let mut seen: Vec<String> = Vec::new();
    let mut items = OV_ITEMS.borrow_mut();
    items.retain(|it| {
        if it.gn > 0 {
            return true; // a group is no app
        }
        let key = if it.app >= 0 { format!("a{}", it.app) } else { sw_icon_key(it).0 };
        let new = !seen.contains(&key);
        if new {
            seen.push(key);
        }
        new
    });
}

/// Panel position while it slides in.
fn sw_present_rc() -> RECT {
    let mut rc = OV_RC.get();
    if alt::anim_for(ALT_STYLE.get(), ALT_ANIM.get()) == alt::ANIM_SLIDE {
        let left = 1.0 - SW_ENTER.get();
        match ALT_STYLE.get() {
            alt::STYLE_SIDE => ov_rc_off(&mut rc, -(left * sf(140.0)) as i32, 0),
            alt::STYLE_SIDE_RIGHT => ov_rc_off(&mut rc, (left * sf(140.0)) as i32, 0),
            _ => ov_rc_off(&mut rc, 0, (left * sf(56.0)) as i32),
        }
    }
    rc
}

/// The previews live in their own window, which moves together with the panel.
fn sw_thumbs_follow() {
    let rc = sw_present_rc();
    let th = OV_TH.get();
    if !th.0.is_null() {
        let _ = unsafe { SetWindowPos(th, None, rc.left, rc.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
    }
}

fn sw_zoom() -> f32 {
    if alt::anim_for(ALT_STYLE.get(), ALT_ANIM.get()) == alt::ANIM_ZOOM { 0.90 + 0.10 * SW_ENTER.get() } else { 1.0 }
}

/// A preview rectangle as shown while the panel zooms in.
fn sw_view_rect(r: RECT) -> RECT {
    let z = sw_zoom();
    if z >= 0.999 {
        return r;
    }
    let rc = OV_RC.get();
    tv_xform_rect(r, (rc.right - rc.left) as f32 / 2.0, (rc.bottom - rc.top) as f32 / 2.0, z, 0.0, 0.0)
}

/// Cards of the icon, reel, carousel and list styles (the panel behind them is already drawn).
fn sw_draw_styled(wf: f32, hf: f32, light: bool, c: &Palette) {
    let style = ALT_STYLE.get();
    let (sel, hot) = (OV_SEL.get(), OV_HOT.get());
    let n = OV_ITEMS.borrow().len();
    let sel_fill = if light { rgba(0, 0, 0, 0.09) } else { rgba(255, 255, 255, 0.15) };
    let hot_fill = if light { rgba(0, 0, 0, 0.045) } else { rgba(255, 255, 255, 0.07) };
    let crad = sf(if style == alt::STYLE_LIST { 10.0 } else { 18.0 });
    // The highlight: slides over the icons, follows the list, and stays put while a reel rolls under it.
    let hl: Option<[f32; 4]> = if style == alt::STYLE_ICONS {
        let of = |r: RECT| [r.left as f32, r.top as f32, r.right as f32, r.bottom as f32];
        SW_GLIDE
            .get()
            .map(|g| {
                let ms = aether_core::anim::scale_ms(SW_GLIDE_MS as f32).max(1.0);
                let t = g.t0.elapsed().as_secs_f32() * 1000.0 / ms;
                let (a, b) = (of(g.from), of(g.to));
                std::array::from_fn(|i| alt::roll(a[i], b[i], t))
            })
            .or_else(|| OV_ITEMS.borrow().get(sel.max(0) as usize).map(|it| of(it.card)))
    } else {
        Some(alt::highlight(style, n, SW_POS.get(), wf, hf, sf(1.0)))
    };
    if let Some(r) = hl {
        fill_rr(r[0], r[1], r[2], r[3], crad, sel_fill, 1.0);
        if style != alt::STYLE_LIST {
            set_color(if light { rgba(0, 0, 0, 0.10) } else { rgba(255, 255, 255, 0.16) }, 1.0);
            ov_outline(&ov_rr(r[0] + 0.5, r[1] + 0.5, r[2] - 0.5, r[3] - 0.5, crad - 0.5), 1.0);
        }
    }
    let thumb_bg = if light { rgba(0, 0, 0, 0.07) } else { rgba(0, 0, 0, 0.30) };
    for i in 0..n {
        let it = OV_ITEMS.borrow()[i];
        let (l, t, r, b) = (it.card.left as f32, it.card.top as f32, it.card.right as f32, it.card.bottom as f32);
        if b <= 0.0 || t >= hf || r <= 0.0 || l >= wf {
            continue;
        }
        let is_sel = i as i32 == sel;
        let is_hot = i as i32 == hot;
        if is_hot && !is_sel {
            fill_rr(l, t, r, b, crad, hot_fill, 1.0);
        }
        match style {
            alt::STYLE_ICONS if it.gn > 0 => {
                let (gw, gh) = (sf(84.0), sf(62.0));
                sw_draw_layout(&it, (l + r - gw) / 2.0, (t + b - gh) / 2.0, gw, gh, light);
            }
            alt::STYLE_ICONS => {
                let sz = sf(76.0);
                sw_draw_item_icon(&it, (l + r - sz) / 2.0, (t + b - sz) / 2.0, sz);
            }
            alt::STYLE_LIST if it.gn > 0 => {
                let (gw, gh) = (sf(38.0), sf(28.0));
                sw_draw_layout(&it, l + sf(7.0), (t + b - gh) / 2.0, gw, gh, light);
                let (x_right, kind_w) = (r - sf(14.0), sf(130.0));
                text(crate::lang::keep(&sw_label(&it)), TF_S.borrow().as_ref(), l + sf(52.0), t, x_right - kind_w - sf(8.0), b, c.text, 1.0);
                text("Side by side", TF_XS.borrow().as_ref(), x_right - kind_w, t, x_right, b, c.sub, 1.0);
            }
            alt::STYLE_LIST => {
                let sz = sf(28.0);
                sw_draw_item_icon(&it, l + sf(12.0), (t + b - sz) / 2.0, sz);
                let app = APPS.borrow().get(it.app.max(0) as usize).filter(|_| it.app >= 0).map(|a| a.name.clone()).unwrap_or_default();
                let title = sw_name(&it);
                let x_right = if is_sel || is_hot { r - sf(40.0) } else { r - sf(14.0) };
                let app_w = if app.is_empty() || app == title { 0.0 } else { sf(130.0) };
                text(crate::lang::keep(&title), TF_S.borrow().as_ref(), l + sf(52.0), t, x_right - app_w - sf(8.0), b, c.text, 1.0);
                if app_w > 0.0 {
                    text(&app, TF_XS.borrow().as_ref(), x_right - app_w, t, x_right, b, c.sub, 1.0);
                }
            }
            _ => {
                let (tl, tt, tx, tb) = (it.thumb.left as f32, it.thumb.top as f32, it.thumb.right as f32, it.thumb.bottom as f32);
                let isz = sf(20.0) * (0.75 + 0.25 * it.dim);
                // A group shows the icons of all its windows.
                let icons = (it.gn as usize).max(1);
                for k in 0..icons {
                    sw_draw_item_icon(&if it.gn > 0 { sw_member(&it, k) } else { it }, tl + sf(2.0) + k as f32 * (isz + sf(3.0)), (t + tt - isz) / 2.0, isz);
                }
                let right = if it.gn == 0 && (is_sel || is_hot) { r - sf(36.0) } else { tx };
                let from = tl + icons as f32 * (isz + sf(3.0)) + sf(7.0);
                text(crate::lang::keep(&sw_label(&it)), TF_S.borrow().as_ref(), from, t, right, tt, c.text, it.dim);
                if it.gn > 0 {
                    for k in 0..it.gn as usize {
                        let m = sw_member_rect(&it, k);
                        let (ml, mt, mr, mb) = (m.left as f32, m.top as f32, m.right as f32, m.bottom as f32);
                        fill_rr(ml, mt, mr, mb, sf(6.0), thumb_bg, it.dim);
                        if (if k == 0 { it.th } else { it.gth[k] }) == 0 {
                            let big = sf(40.0) * it.dim;
                            sw_draw_item_icon(&sw_member(&it, k), (ml + mr - big) / 2.0, (mt + mb - big) / 2.0, big);
                        }
                    }
                    continue;
                }
                fill_rr(tl, tt, tx, tb, sf(10.0), thumb_bg, it.dim);
                // Minimized windows often have an empty preview: show the icon there too.
                if it.th == 0 || unsafe { IsIconic(it.h) }.as_bool() {
                    let big = sf(56.0) * it.dim;
                    sw_draw_item_icon(&it, (tl + tx - big) / 2.0, (tt + tb - big) / 2.0, big);
                }
            }
        }
        if is_sel || is_hot {
            for (_, xr) in sw_x_rects(&it) {
                let hx = is_hot && OV_HOT_X.get();
                let (xl, xt, xx, xb) = (xr.left as f32, xr.top as f32, xr.right as f32, xr.bottom as f32);
                if hx {
                    fill_rr(xl, xt, xx, xb, (xx - xl) / 2.0, rgba(196, 43, 28, 1.0), 1.0);
                }
                let gc = if hx { rgba(255, 255, 255, 1.0) } else { c.text };
                glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), (xl + xx) / 2.0, (xt + xb) / 2.0, sf(9.0), gc, 1.0);
            }
        }
    }
    if style == alt::STYLE_ICONS {
        let shown = if hot >= 0 { hot } else { sel };
        let name = OV_ITEMS.borrow().get(shown.max(0) as usize).copied().map(|it| {
            if it.gn > 0 {
                return sw_label(&it);
            }
            APPS.borrow().get(it.app.max(0) as usize).filter(|_| it.app >= 0).map(|a| a.name.clone()).unwrap_or_else(|| sw_name(&it))
        });
        if let Some(name) = name {
            let (t, b) = alt::icon_name_band(hf, sf(1.0));
            text(crate::lang::keep(&name), TF_SSC.borrow().as_ref(), sf(16.0), t, wf - sf(16.0), b, c.text, 1.0);
        }
    }
}

/// The alpha of the Alt+Tab thumbnails (0–255), which follows the panel's fade. Only cards with a thumbnail.
fn sw_thumb_alpha(a: u8) {
    for it in OV_ITEMS.borrow().iter() {
        let p = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_OPACITY,
            opacity: (a as f32 * it.dim) as u8,
            ..Default::default()
        };
        for t in std::iter::once(it.th).chain(it.gth.iter().copied()) {
            if t != 0 {
                let _ = unsafe { DwmUpdateThumbnailProperties(t, &p) };
            }
        }
    }
}

/// The `SW_ICONS` key and exe of item `it`. Key = the exe when the window has a program with one, otherwise
/// `#<hwnd>`.
fn sw_icon_key(it: &OvItem) -> (String, String) {
    let exe = if it.app < 0 {
        String::new()
    } else {
        APPS.borrow().get(it.app as usize).map(|a| a.exe.clone()).unwrap_or_default()
    };
    let key = if exe.is_empty() { format!("#{}", it.h.0 as usize) } else { exe.clone() };
    (key, exe)
}

/// Loads the large icons of `OV_ITEMS` that aren't in `SW_ICONS` and drops the ones no longer used. From the exe
/// (`sw_big_icon`), otherwise from the window (`window_icon_src`), so that windows without a program have an icon
/// too. UI thread only.
fn sw_load_icons() {
    let px = sf(if ALT_STYLE.get() == alt::STYLE_ICONS { 76.0 } else { SW_BIG_ICON0 }).round() as i32;
    let want: Vec<(String, String, HWND)> = OV_ITEMS
        .borrow()
        .iter()
        .chain(SW_MEMBERS.borrow().iter())
        .map(|it| {
            let (key, exe) = sw_icon_key(it);
            (key, exe, it.h)
        })
        .collect();
    let mut cache = SW_ICONS.borrow_mut();
    static LOADED_PX: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
    if LOADED_PX.replace(px) != px {
        for (_, mut ic) in cache.drain(..) {
            icon_free(&mut ic);
        }
    }
    let mut i = 0;
    while i < cache.len() {
        // `#<hwnd>` entries are always read again: a window handle can be used again for another window.
        if !cache[i].0.starts_with('#') && want.iter().any(|(k, _, _)| *k == cache[i].0) {
            i += 1;
        } else {
            let (_, mut ic) = cache.remove(i);
            icon_free(&mut ic);
        }
    }
    for (key, exe, h) in want {
        if cache.iter().any(|(k, _)| *k == key) {
            continue;
        }
        if !exe.is_empty() {
            // Read beside: until it is here the icon of the taskbar stands in for it.
            use super::icon_worker::{ask, Place, Whose};
            ask(Whose::Switch(key.clone()), vec![Place::Exe(exe.clone()), Place::Name(exe)], px);
            cache.push((key, Icon::default()));
            continue;
        }
        if let Some(src) = window_icon_src(h, px) {
            let mut ic = Icon::default();
            ic.src = Some(src);
            cache.push((key, ic));
        }
    }
}

/// A large icon has been read (icon_worker.rs).
pub fn sw_icon_done(key: &str, src: Option<IWICBitmapSource>) {
    let Some(src) = src else { return };
    if let Some((_, ic)) = SW_ICONS.borrow_mut().iter_mut().find(|(k, _)| k == key) {
        icon_free(ic);
        ic.src = Some(src);
    }
    if OV_MODE.get() == OV_SWITCH && OV_SHOWN.get() {
        ov_render();
    }
}

/// Draws the icon of `it` in (x, y, sz): the large one from `SW_ICONS`, or else its taskbar icon.
fn sw_draw_item_icon(it: &OvItem, x: f32, y: f32, sz: f32) {
    let (key, _) = sw_icon_key(it);
    let pos = SW_ICONS.borrow().iter().position(|(k, i)| *k == key && i.src.is_some());
    match pos {
        Some(p) => draw_icon_at(&mut SW_ICONS.borrow_mut()[p].1, x, y, sz, 1.0),
        None => {
            if it.app < 0 {
                return;
            }
            let mut apps = APPS.borrow_mut();
            let Some(a) = apps.get_mut(it.app as usize) else { return };
            draw_icon_at(&mut a.icon, x, y, sz, 1.0);
        }
    }
}

/// Draws Alt+Tab like Windows does: a translucent rounded panel, one card per program (title above, DWM thumbnail
/// below), and the highlight. Called from `ov_render` in SWITCH mode.
fn ov_render_switch() {
    let ui = OV_UI.get();
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    if ui.0.is_null() {
        return;
    }
    let rc = OV_RC.get();
    let wi = rc.right - rc.left;
    let hi = rc.bottom - rc.top;
    let (wf, hf) = (wi as f32, hi as f32);
    ensure_mem(wi, hi);
    let brc = RECT { left: 0, top: 0, right: wi, bottom: hi };
    if unsafe { rt.BindDC(MEMDC.get(), &brc) }.is_err() {
        return;
    }
    // SAFETY: rt is a valid Direct2D target; BindDC succeeded above.
    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        let z = sw_zoom();
        rt.SetTransform(&windows_numerics::Matrix3x2 {
            M11: z,
            M12: 0.0,
            M21: 0.0,
            M22: z,
            M31: wf * (1.0 - z) / 2.0,
            M32: hf * (1.0 - z) / 2.0,
        });
    }
    let light = LIGHT.get();
    let c = *PALETTE.borrow();
    let sel = OV_SEL.get();
    let hot_i = OV_HOT.get();
    let rad = sw_panel_rad();
    let trad = sf(SW_ROW_RAD0);
    // The blurred background (`sw_blur_capture`) is drawn first; the panel's tint is then more transparent, so that
    // the blur can be seen.
    let blur_ok = sw_blur_draw(&rt, wf, hf, rad);
    let (pa_d, pa_l): (f32, f32) = if blur_ok { (0.55, 0.60) } else { (0.82, 0.88) };
    let panel = if light { rgba(245, 245, 245, pa_l) } else { rgba(30, 30, 30, pa_d) };
    let edge = if light { rgba(0, 0, 0, 0.12) } else { rgba(255, 255, 255, 0.10) };
    let sel_fill = if light { rgba(0, 0, 0, 0.06) } else { rgba(255, 255, 255, 0.10) };
    let hot_fill = if light { rgba(0, 0, 0, 0.03) } else { rgba(255, 255, 255, 0.06) };
    fill_rr(0.0, 0.0, wf, hf, rad, panel, 1.0);
    let rr = ov_rr(0.5, 0.5, wf - 0.5, hf - 0.5, rad);
    set_color(edge, 1.0);
    ov_outline(&rr, 1.0);

    if ALT_STYLE.get() != alt::STYLE_PREVIEWS {
        sw_draw_styled(wf, hf, light, &c);
        sw_end_draw(&rt, ui);
        return;
    }

    // One card per program: the title (small icon + name) at the top, then the thumbnail area. `ov_thumbs` draws the
    // DWM thumbnails above the panel; here only the highlight, the placeholder and the large icon of windows without
    // a thumbnail (minimized).
    let items_n = OV_ITEMS.borrow().len();
    let thumb_bg = if light { rgba(0, 0, 0, 0.06) } else { rgba(0, 0, 0, 0.25) };
    let head_isz = sf(SW_HEAD_ICON0);
    let big_isz = sf(SW_BIG_ICON0);
    // The highlight in motion (`sw_select`): glides from the old card to the new one with a cubic ease-out. Meanwhile
    // the selected card has no highlight of its own.
    let glide_rc: Option<RECT> = SW_GLIDE.get().map(|g| {
        let el = g.t0.elapsed().as_millis();
        let t = (el as f32 / SW_GLIDE_MS as f32).clamp(0.0, 1.0);
        let e = 1.0 - (1.0 - t).powi(3);
        let mix = |a: i32, b: i32| (a as f32 + (b - a) as f32 * e).round() as i32;
        RECT {
            left: mix(g.from.left, g.to.left),
            top: mix(g.from.top, g.to.top),
            right: mix(g.from.right, g.to.right),
            bottom: mix(g.from.bottom, g.to.bottom),
        }
    });
    if let Some(g) = glide_rc {
        fill_rr(g.left as f32, g.top as f32, g.right as f32, g.bottom as f32, trad, sel_fill, 1.0);
    }
    for i in 0..items_n {
        let it = OV_ITEMS.borrow()[i];
        let cr = it.card;
        let (l, t) = (cr.left as f32, cr.top as f32);
        let (r, b) = (cr.right as f32, cr.bottom as f32);
        if b <= 0.0 || t >= hf {
            continue; // cards outside the panel
        }
        if i as i32 == sel {
            if glide_rc.is_none() {
                fill_rr(l, t, r, b, trad, sel_fill, 1.0);
            }
        } else if i as i32 == hot_i {
            fill_rr(l, t, r, b, trad, hot_fill, 1.0);
        }
        let tr = it.thumb;
        let (tl, tt) = (tr.left as f32, tr.top as f32);
        let (tx, tb) = (tr.right as f32, tr.bottom as f32);
        // The title: small icon on the left, title beside it (vertically centered, see `text`), the X button at the
        // right when the card is hovered or selected. A snap group's card divides the title among its members (each
        // with icon, name and X).
        let iy = t + (tt - t - head_isz) / 2.0;
        let show_x = i as i32 == sel || i as i32 == hot_i;
        let xs = sw_x_rects(&it);
        let n_seg = (it.gn as usize).max(1);
        let seg_w = (r - l) / n_seg as f32;
        for k in 0..n_seg {
            let m = if it.gn > 0 { sw_member(&it, k) } else { it };
            let sx = if it.gn > 0 { l + seg_w * k as f32 + sf(6.0) } else { tl };
            let xr = xs[k.min(xs.len() - 1)].1;
            let right = if show_x { xr.left as f32 - sf(4.0) } else if it.gn > 0 { l + seg_w * (k + 1) as f32 - sf(4.0) } else { tx };
            sw_draw_item_icon(&m, sx, iy, head_isz);
            let name = sw_name(&m);
            text(crate::lang::keep(&name), TF_S.borrow().as_ref(), sx + head_isz + sf(SW_TEXT_GAP0), t, right, tt, c.text, 1.0);
            if show_x {
                let hx = i as i32 == hot_i && OV_HOT_X.get() && OV_HOT_M.get() == k as i32;
                if hx {
                    fill_rr(xr.left as f32, xr.top as f32, xr.right as f32, xr.bottom as f32, sf(5.0), rgba(196, 43, 28, 1.0), 1.0);
                }
                let gc = if hx { rgba(255, 255, 255, 1.0) } else { c.text };
                glyph(
                    0xE711,
                    TF_GLYPH_SM.borrow().as_ref(),
                    (xr.left + xr.right) as f32 / 2.0,
                    (xr.top + xr.bottom) as f32 / 2.0,
                    sf(10.0),
                    gc,
                    1.0,
                );
            }
        }
        // Thumbnail area: a placeholder, covered by the DWM thumbnail when there is one.
        fill_rr(tl, tt, tx, tb, trad, thumb_bg, 1.0);
        if it.gn > 0 {
            // Group card: one placeholder per member (each member's DWM thumbnail is drawn above it).
            for k in 0..it.gn as usize {
                let mr = sw_member_rect(&it, k);
                fill_rr(mr.left as f32, mr.top as f32, mr.right as f32, mr.bottom as f32, sf(4.0), thumb_bg, 1.0);
            }
        } else if it.th == 0 {
            // Without a thumbnail (minimized): a large icon in the middle.
            let cx = (tl + tx) / 2.0 - big_isz / 2.0;
            let cy = (tt + tb) / 2.0 - big_isz / 2.0;
            sw_draw_item_icon(&it, cx, cy, big_isz);
        }
    }
    sw_end_draw(&rt, ui);
}

fn sw_end_draw(rt: &ID2D1DCRenderTarget, ui: HWND) {
    // The target is shared with the rest of the shell: leave no scale behind.
    unsafe {
        rt.SetTransform(&windows_numerics::Matrix3x2::identity());
        let _ = rt.EndDraw(None, None);
    }
    layer_present(ui, &sw_present_rc(), SW_ALPHA.get());
}

// ---------------------------------------------------------------- Task View

/// works out the layout of Task View's window and desktop cards again.
fn tv_relayout() {
    if OV_MODE.get() != OV_TV {
        return;
    }
    ov_unthumb();
    vd_scan();
    ov_collect();
    let rc = OV_RC.get();
    let wi = rc.right - rc.left;
    let hi = rc.bottom - rc.top;
    let cnt = VD_COUNT.get();
    let nd = if cnt < VD_MAX { cnt + 1 } else { cnt };
    let gap = s(16.0);
    let max_cw = ((wi - s(80.0) - (nd - 1).max(0) * gap) / nd.max(1)).clamp(s(132.0), s(212.0));
    let cw = max_cw;
    let ih = ((cw - s(12.0)) as f32 * hi as f32 / wi.max(1) as f32) as i32;
    let ch = ih + s(6.0) + s(30.0);
    let mut x = (wi - (nd * cw + (nd - 1) * gap)) / 2;
    let y = s(24.0);
    {
        let mut dk = OV_DK.borrow_mut();
        for r in dk.iter_mut() {
            *r = ov_rc(0, 0, 0, 0); // SetRectEmpty
        }
        for k in 0..nd.max(0) as usize {
            dk[k] = ov_rc(x, y, x + cw, y + ch);
            x += cw + gap;
        }
    }
    let top = (y + ch + s(34.0)) as f32;
    let side = sf(56.0);
    let bottom = sf(48.0);
    let (gw, gh) = ov_layout(wi as f32 - 2.0 * side, hi as f32 - top - bottom, sf(240.0));
    ov_offset(
        ((wi as f32 - gw) / 2.0) as i32,
        (top + (hi as f32 - top - bottom - gh) / 2.0) as i32,
    );
    let n = OV_ITEMS.borrow().len() as i32;
    if OV_SEL.get() >= n {
        OV_SEL.set(n - 1);
    }
    OV_HOT.set(-1);
    ov_thumbs();
    ov_render();
}

/// opens Task View on the active window's screen.
fn tv_open() {
    super::desk_menu_ui::desk_menu_close();
    panel_close();
    if OV_MODE.get() == OV_SWITCH {
        ov_close();
        at_reset_sticky(); // Win+Tab closes a sticky Alt+Tab panel: its state is reset too
    }
    if OV_MODE.get() == OV_TV {
        if TV_PHASE.get() == 2 {
            // Re-open smoothly mid-exit animation!
            TV_PHASE.set(1);
            TV_ANIM_FROM.set(TV_ANIM_P.get());
            TV_ANIM_T0.set(Some(Instant::now()));
            TV_CLOSE_ACTIVATE.set(None);
            tv_anim_kick();
        }
        return;
    }
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let fg = unsafe { GetForegroundWindow() };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY), &mut mi);
    }
    OV_RC.set(mi.rcMonitor);
    OV_MODE.set(OV_TV);
    OV_SEL.set(0);
    OV_HOT.set(-1);
    OV_DK_HOT.set(-1);
    let anim_on = aether_core::anim::is_enabled();
    TV_PHASE.set(if anim_on { 1 } else { 0 });
    TV_ANIM_FROM.set(0.0);
    TV_ANIM_P.set(if anim_on { 0.0 } else { 1.0 });
    TV_ANIM_T0.set(anim_on.then(Instant::now));
    TV_CLOSE_ACTIVATE.set(None);
    TV_SW_T0.set(None);
    TV_SW_DIR.set(0);

    let bg = ov_make_wnd(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE);
    let ui = ov_make_wnd(WS_EX_LAYERED);
    let th = ov_make_wnd(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE);
    OV_BG.set(bg);
    OV_UI.set(ui);
    OV_TH.set(th);
    if ui.0.is_null() || th.0.is_null() {
        ov_close();
        return;
    }
    let desk = tv_desktop_source();
    let mut bg_th: isize = 0;
    if !bg.0.is_null() && !desk.0.is_null() {
        if let Ok(v) = unsafe { DwmRegisterThumbnail(bg, desk) } {
            bg_th = v;
        }
    }
    OV_BG_TH.set(bg_th);
    if bg_th != 0 {
        let mut ds = RECT::default();
        let _ = unsafe { GetWindowRect(desk, &mut ds) };
        let rc = OV_RC.get();
        let src = ov_rc(rc.left - ds.left, rc.top - ds.top, rc.right - ds.left, rc.bottom - ds.top);
        let dst = ov_rc(0, 0, rc.right - rc.left, rc.bottom - rc.top);
        ov_thumb_props_alpha(bg_th, dst, Some(&src), false, true, if anim_on { 0 } else { 255 });
    }
    if !bg.0.is_null() {
        let _ = unsafe { ShowWindow(bg, SW_SHOWNA) };
    }
    tv_relayout();
    unsafe {
        let _ = ShowWindow(ui, SW_SHOW);
        let _ = ShowWindow(th, SW_SHOWNA);
        let _ = SetForegroundWindow(ui); // Esc, arrows, Enter
        let _ = SetWindowPos(th, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        if !bg.0.is_null() {
            let _ = SetWindowPos(bg, Some(ui), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
    if anim_on {
        tv_anim_kick();
    }
}

fn tv_finish_close(activate: Option<HWND>) {
    ov_close();
    match activate {
        Some(a) if !a.0.is_null() && unsafe { IsWindow(Some(a)) }.as_bool() => activate_window(a),
        _ => {
            let tk = TK_MSG.get();
            if !tk.0.is_null() {
                unsafe { SetTimer(Some(tk), TKT_FOCUS as usize, 30, None) };
            }
        }
    }
}

/// closes the overlay with a smooth transition; the focus goes to `activate`, if any.
fn tv_close(activate: Option<HWND>) {
    if OV_MODE.get() != OV_TV {
        return;
    }
    if !aether_core::anim::is_enabled() {
        tv_finish_close(activate);
        return;
    }
    if TV_PHASE.get() == 2 {
        if activate.is_some() {
            TV_CLOSE_ACTIVATE.set(activate);
        }
        return;
    }
    TV_PHASE.set(2);
    TV_ANIM_FROM.set(TV_ANIM_P.get());
    TV_ANIM_T0.set(Some(Instant::now()));
    TV_CLOSE_ACTIVATE.set(activate);
    tv_anim_kick();
}

/// opens or closes Task View (from core_c3 on Win+Tab, or a gesture).
pub fn tv_toggle() {
    if !SHELL_MODE.get() || TK_MSG.get().0.is_null() {
        return;
    }
    if OV_MODE.get() == OV_TV {
        tv_close(None);
    } else {
        tv_open();
    }
}

/// Is Task View open?
pub fn tv_is_open() -> bool {
    OV_MODE.get() == OV_TV
}

/// The overlay's mode (`OV_NONE` / `OV_SWITCH` / `OV_TV`); read by the diagnosis.
pub fn ov_mode() -> i32 {
    OV_MODE.get()
}

/// the window card at (x, y), and whether the point is on its X button.
fn ov_hit_item(x: i32, y: i32) -> (i32, bool) {
    let items = OV_ITEMS.borrow();
    for (i, it) in items.iter().enumerate() {
        if !ov_pt_in(&it.card, x, y) {
            continue;
        }
        if OV_MODE.get() == OV_SWITCH {
            let hit = sw_x_rects(it).into_iter().find(|(_, r)| ov_pt_in(r, x, y)).map(|(k, _)| k as i32);
            OV_HOT_M.set(hit.unwrap_or(-1));
            return (i as i32, hit.is_some());
        }
        let xr = ov_close_rect(&it.card);
        let on_x = OV_MODE.get() == OV_TV && ov_pt_in(&xr, x, y);
        return (i as i32, on_x);
    }
    OV_HOT_M.set(-1);
    (-1, false)
}

/// The group member under Alt+Tab's X button (-1 = none); `OV_HOT_M_DRAWN` = the value that was drawn last.
static OV_HOT_M: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
static OV_HOT_M_DRAWN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

/// Alt+Tab's X button at the right end of a card's title. In a group card every member has its own X.
fn sw_x_rects(it: &OvItem) -> Vec<(usize, RECT)> {
    let c = it.card;
    match ALT_STYLE.get() {
        alt::STYLE_PREVIEWS => {}
        alt::STYLE_ICONS => return Vec::new(), // an icon stands for the whole app
        // Which of its windows would it close? Each of them has a card of its own with an x.
        _ if it.gn > 0 => return Vec::new(),
        style => {
            let sz = s(24.0);
            let mid = if style == alt::STYLE_LIST { (c.top + c.bottom) / 2 } else { (c.top + it.thumb.top) / 2 };
            let right = c.right - s(8.0);
            return vec![(0, ov_rc(right - sz, mid - sz / 2, right, mid + sz / 2))];
        }
    }
    let top = c.top + s(5.0);
    let bot = (it.thumb.top - s(3.0)).max(top + s(16.0));
    let sz = (bot - top).min(s(26.0));
    let n = (it.gn as i32).max(1);
    let seg = (c.right - c.left) / n;
    (0..n)
        .map(|k| {
            let right = c.left + seg * (k + 1) - s(4.0);
            let mid = (top + bot) / 2;
            (k as usize, ov_rc(right - sz, mid - sz / 2, right, mid + sz / 2))
        })
        .collect()
}

/// Closes a window (member `k` of card `i`) from Alt+Tab without closing the panel; the other cards are arranged
/// again.
fn sw_close_member(i: i32, k: i32) {
    let Some(it) = OV_ITEMS.borrow().get(i.max(0) as usize).copied() else { return };
    let k = k.max(0) as usize;
    let h = if it.gn > 0 { it.gh[k.min(it.gn as usize - 1)] } else { it.h };
    unsafe {
        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    super::snap::snap_on_window_closed(h);
    // Release the thumbnails of the cards concerned, then remove `h` from its own card and from its snap group.
    {
        let mut items = OV_ITEMS.borrow_mut();
        let mut updated: Vec<OvItem> = Vec::with_capacity(items.len());
        for mut item in items.drain(..) {
            if item.gn > 0 {
                let members: Vec<(HWND, [f32; 4])> = (0..item.gn as usize)
                    .filter(|&m| item.gh[m] != h)
                    .map(|m| (item.gh[m], item.gf[m]))
                    .collect();
                if members.len() != item.gn as usize {
                    for t in std::iter::once(item.th).chain(item.gth.iter().copied()) {
                        if t != 0 {
                            let _ = unsafe { DwmUnregisterThumbnail(t) };
                        }
                    }
                    item.th = 0;
                    item.gth = [0; 4];
                    if members.len() >= 2 {
                        item.gh = [HWND(std::ptr::null_mut()); 4];
                        item.gf = [[0.0; 4]; 4];
                        for (idx_m, (mh, mf)) in members.iter().enumerate() {
                            item.gh[idx_m] = *mh;
                            item.gf[idx_m] = *mf;
                        }
                        item.gn = members.len() as u8;
                        item.h = item.gh[0];
                        if let Some(mm) = SW_MEMBERS.borrow().iter().find(|m| m.h == item.h) {
                            item.title = mm.title;
                            item.app = mm.app;
                        }
                        updated.push(item);
                    }
                    // If group dropped to <2 members, drop the redundant group card (individual window card remains).
                } else {
                    updated.push(item);
                }
            } else if item.h == h {
                if item.th != 0 {
                    let _ = unsafe { DwmUnregisterThumbnail(item.th) };
                }
            } else {
                updated.push(item);
            }
        }
        *items = updated;
    }
    let n = OV_ITEMS.borrow().len() as i32;
    if n == 0 {
        ov_close();
        at_reset_sticky();
        at_reset_active();
        return;
    }
    if OV_SEL.get() >= n {
        OV_SEL.set(n - 1);
    }
    OV_HOT.set(-1);
    OV_HOT_M.set(-1);
    sw_relayout();
}

/// Arranges the visible Alt+Tab panel again (after a card was closed).
fn sw_relayout() {
    let ui = OV_UI.get();
    let th = OV_TH.get();
    let Some(first) = OV_ITEMS.borrow().first().map(|it| it.h) else { return };
    // Release the old thumbnails; the cards move.
    {
        let mut items = OV_ITEMS.borrow_mut();
        for it in items.iter_mut() {
            for t in std::iter::once(&mut it.th).chain(it.gth.iter_mut()) {
                if *t != 0 {
                    let _ = unsafe { DwmUnregisterThumbnail(*t) };
                    *t = 0;
                }
            }
        }
    }
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(first, MONITOR_DEFAULTTOPRIMARY), &mut mi);
    }
    let m = mi.rcMonitor;
    SW_ROLL.set(None);
    SW_POS.set(OV_SEL.get().max(0) as f32);
    let old = OV_RC.get();
    let rc = sw_panel_rect(m);
    OV_RC.set(rc);
    if old.right - old.left != rc.right - rc.left || old.bottom - old.top != rc.bottom - rc.top {
        // The old blur has the wrong size now; the panel uses an opaque color instead.
        sw_blur_drop();
    }
    if !th.0.is_null() {
        unsafe {
            let _ = SetWindowPos(th, Some(HWND_TOPMOST), rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOACTIVATE);
        }
    }
    if ui.0.is_null() {
        return;
    }
    if ALT_STYLE.get() != alt::STYLE_PREVIEWS {
        ov_thumbs();
    }
    ov_render();
    ov_thumbs();
    sw_thumb_alpha(SW_ALPHA.get());
}

/// the desktop card (0..=VD_MAX) at (x, y), and whether the point is on its X button.
fn ov_hit_desk(x: i32, y: i32) -> (i32, bool) {
    if OV_MODE.get() != OV_TV {
        return (-1, false);
    }
    let dk = OV_DK.borrow();
    for k in 0..=(VD_MAX as usize) {
        if ov_rc_empty(&dk[k]) || !ov_pt_in(&dk[k], x, y) {
            continue;
        }
        let r = dk[k];
        let xr = ov_rc(r.right - s(28.0), r.bottom - s(28.0), r.right - s(2.0), r.bottom - s(2.0));
        let cnt = VD_COUNT.get();
        let on_x = (k as i32) < cnt && cnt > 1 && ov_pt_in(&xr, x, y);
        return (k as i32, on_x);
    }
    (-1, false)
}

/// The window of card `i` (null when there is none).
fn ov_item_h(i: i32) -> HWND {
    if i < 0 {
        return ov_null();
    }
    let items = OV_ITEMS.borrow();
    match items.get(i as usize) {
        Some(it) => it.h,
        None => ov_null(),
    }
}

/// Asks a card's window to close and plans a new layout of Task View (350 ms).
fn ov_post_close(h: HWND) {
    unsafe {
        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        SetTimer(Some(TK_MSG.get()), TKT_TVREBUILD as usize, 350, None);
    }
}

/// a window card's right-click menu (move to another desktop, or close the window).
fn tv_menu(i: i32, pt: POINT) {
    let h = ov_item_h(i);
    let Ok(m) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let Ok(sub) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let cnt = VD_COUNT.get();
    let cur = VD_CUR.get();
    for k in 0..cnt {
        if k == cur {
            continue;
        }
        let t = to_wide_z(&format!("Desktop {}", k + 1));
        let _ = unsafe { crate::lang::AppendMenuW(sub, MF_STRING, (100 + k) as usize, pcw(&t)) };
    }
    if cnt < VD_MAX {
        let t = to_wide_z("New desktop");
        let _ = unsafe { crate::lang::AppendMenuW(sub, MF_STRING, (100 + cnt) as usize, pcw(&t)) };
    }
    let t_pindah = to_wide_z("Move to");
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_POPUP, sub.0 as usize, pcw(&t_pindah)) };
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
    let close_text = to_wide_z("Close window");
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_STRING, 1, pcw(&close_text)) };
    let c = track_menu(m, OV_UI.get(), pt, false);
    let _ = unsafe { DestroyMenu(m) };
    if OV_MODE.get() != OV_TV {
        return;
    }
    if c == 1 {
        ov_post_close(h);
    } else if c >= 100 {
        vd_move(h, c - 100);
        let _ = unsafe { KillTimer(Some(TK_MSG.get()), TKT_FOCUS as usize) };
        tv_relayout();
    }
}

/// mouse messages of the overlay's UI window; (`x`, `y`) are window coordinates.
fn ov_mouse(m: u32, x: i32, y: i32) {
    let (hi, ix) = ov_hit_item(x, y);
    let (hd, dx) = ov_hit_desk(x, y);
    if m == WM_LBUTTONDBLCLK && OV_MODE.get() == OV_TV && hd >= 0 && hd < VD_COUNT.get() && !dx {
        tv_rename_start(hd);
        return;
    }
    if m == WM_LBUTTONDOWN {
        if OV_MODE.get() == OV_TV && TV_RENAME_IDX.get() >= 0 && hd != TV_RENAME_IDX.get() {
            tv_rename_commit();
        }
        if OV_MODE.get() == OV_TV && hi >= 0 && !ix {
            TV_DRAG_ITEM.set(hi);
            TV_DRAG_ON.set(false);
            TV_DRAG_PT0.set(POINT { x, y });
            TV_DRAG_CUR.set(POINT { x, y });
            unsafe { SetCapture(OV_UI.get()) };
        }
        return;
    }
    if m == WM_MOUSEMOVE {
        if !OV_TRACK.get() {
            let mut t = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: OV_UI.get(),
                dwHoverTime: 0,
            };
            OV_TRACK.set(unsafe { TrackMouseEvent(&mut t) }.is_ok());
        }
        if OV_MODE.get() == OV_TV && TV_DRAG_ITEM.get() >= 0 {
            let p0 = TV_DRAG_PT0.get();
            TV_DRAG_CUR.set(POINT { x, y });
            if !TV_DRAG_ON.get() && ((x - p0.x).abs() >= s(6.0) || (y - p0.y).abs() >= s(6.0)) {
                TV_DRAG_ON.set(true);
            }
            if TV_DRAG_ON.get() {
                OV_DK_HOT.set(hd);
                ov_render();
                return;
            }
        }
        if hi != OV_HOT.get()
            || ix != OV_HOT_X.get()
            || hd != OV_DK_HOT.get()
            || dx != OV_DK_HOT_X.get()
            || OV_HOT_M.get() != OV_HOT_M_DRAWN.get()
        {
            OV_HOT_M_DRAWN.set(OV_HOT_M.get());
            OV_HOT.set(hi);
            OV_HOT_X.set(ix);
            OV_DK_HOT.set(hd);
            OV_DK_HOT_X.set(dx);
            // A reel would roll away under the pointer, so there hovering only marks the card.
            if OV_MODE.get() == OV_SWITCH && hi >= 0 && hi != OV_SEL.get() && !alt::scrolls(ALT_STYLE.get()) {
                OV_SEL.set(hi);
                SW_GLIDE.set(None); // hovering moves the highlight at once, without animation
                ov_acc_sel_changed();
            }
            ov_render();
        }
        return;
    }
    if m == WM_LBUTTONUP {
        if OV_MODE.get() == OV_TV && TV_DRAG_ITEM.get() >= 0 {
            let drag_idx = TV_DRAG_ITEM.get();
            let was_drag = TV_DRAG_ON.get();
            TV_DRAG_ITEM.set(-1);
            TV_DRAG_ON.set(false);
            let _ = unsafe { ReleaseCapture() };
            if was_drag {
                let target_h = ov_item_h(drag_idx);
                if hd >= 0 && !target_h.0.is_null() && hd != VD_CUR.get() {
                    // Move window to target desktop (or auto-create when dropped on + New desktop)
                    // while preserving its exact rect, monitor, DPI, and maximized/normal state.
                    vd_move(target_h, hd);
                    let _ = unsafe { KillTimer(Some(TK_MSG.get()), TKT_FOCUS as usize) };
                    tv_relayout();
                } else {
                    ov_render();
                }
                return;
            }
        }
        if OV_MODE.get() == OV_SWITCH {
            if hi >= 0 && ix {
                sw_close_member(hi, OV_HOT_M.get());
                return;
            }
            if hi >= 0 {
                OV_SEL.set(hi);
                at_reset_active();
                sw_commit(0);
            }
            return;
        }
        if hi >= 0 && ix {
            ov_post_close(ov_item_h(hi));
            return;
        }
        if hi >= 0 {
            tv_close(Some(ov_item_h(hi)));
            return;
        }
        if hd >= 0 && dx {
            vd_close(hd);
            tv_relayout();
            return;
        }
        if hd >= 0 && hd == VD_COUNT.get() {
            vd_new(false);
            tv_relayout();
            return;
        }
        if hd >= 0 {
            let old_d = VD_CUR.get();
            if hd != old_d {
                vd_go(hd, false);
                if aether_core::anim::is_enabled() {
                    TV_SW_DIR.set(if hd > old_d { 1 } else { -1 });
                    TV_SW_T0.set(Some(Instant::now()));
                }
                tv_relayout();
                if aether_core::anim::is_enabled() {
                    tv_anim_kick();
                }
            }
            return;
        }
        tv_close(None);
        return;
    }
    if m == WM_MBUTTONUP && OV_MODE.get() == OV_TV && hi >= 0 {
        ov_post_close(ov_item_h(hi));
        return;
    }
    if m == WM_RBUTTONUP && OV_MODE.get() == OV_TV {
        let rc = OV_RC.get();
        let pt = POINT { x: x + rc.left, y: y + rc.top };
        if hi >= 0 {
            tv_menu(hi, pt);
        } else if hd >= 0 && hd < VD_COUNT.get() {
            tv_desk_menu(hd, pt);
        }
    }
}

/// Right-click menu on a Virtual Desktop card in Task View (Rename / Close).
fn tv_desk_menu(desk_idx: i32, pt: POINT) {
    let Ok(m) = (unsafe { CreatePopupMenu() }) else { return };
    sync_popup_menu_theme(!LIGHT.get());
    let cnt = VD_COUNT.get();
    let cmd = unsafe {
        let _ = crate::lang::AppendMenuW(m, MF_STRING, 1, w!("Rename desktop..."));
        if cnt > 1 {
            let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = crate::lang::AppendMenuW(m, MF_STRING, 2, w!("Close desktop"));
        }
        let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, None, OV_UI.get(), None).0;
        let _ = DestroyMenu(m);
        c
    };
    if cmd == 1 {
        tv_rename_start(desk_idx);
    } else if cmd == 2 && cnt > 1 {
        vd_close(desk_idx);
        tv_relayout();
    }
}

/// keys in Task View's UI window (Esc, arrows, Tab, Enter, Space, Delete, F2 inline rename).
fn tv_key(vk: u16) {
    if OV_MODE.get() != OV_TV {
        return;
    }
    if TV_RENAME_IDX.get() >= 0 {
        if vk == VK_RETURN.0 {
            tv_rename_commit();
        } else if vk == VK_ESCAPE.0 {
            tv_rename_cancel();
        } else {
            let mut buf = TV_RENAME_BUF.borrow_mut();
            if crate::text_edit::key("tv-rename", &mut buf, vk, 48) {
                drop(buf);
                ov_render();
            }
        }
        return;
    }
    if vk == VK_F2.0 {
        tv_rename_start(VD_CUR.get());
        return;
    }
    if vk == VK_ESCAPE.0 {
        tv_close(None);
        return;
    }
    let n = OV_ITEMS.borrow().len() as i32;
    if n == 0 {
        return;
    }
    let sel = OV_SEL.get();
    if vk == VK_RIGHT.0 || vk == VK_DOWN.0 || vk == VK_TAB.0 {
        OV_SEL.set((sel + 1) % n);
        ov_render();
    } else if vk == VK_LEFT.0 || vk == VK_UP.0 {
        OV_SEL.set((sel - 1 + n) % n);
        ov_render();
    } else if (vk == VK_RETURN.0 || vk == VK_SPACE.0) && sel >= 0 {
        tv_close(Some(ov_item_h(sel)));
    } else if vk == VK_DELETE.0 && sel >= 0 {
        ov_post_close(ov_item_h(sel));
    }
}

/// task messages (WM_W12_TASK), handled on the UI thread.
fn tk_task(k: i32, lp: isize) {
    match k {
        TK_SW_STEP if lp == SW_VSTEP_UP => sw_vstep(false),
        TK_SW_STEP if lp == SW_VSTEP_DOWN => sw_vstep(true),
        TK_SW_STEP => sw_step(if lp > 0 { 1 } else { -1 }, lp == 1 || lp == -1),
        TK_SW_COMMIT => sw_commit(lp as usize),
        TK_SW_CANCEL => {
            if OV_MODE.get() == OV_SWITCH {
                ov_close();
            }
        }
        TK_TASKVIEW => {
            if lp == 0 {
                tv_toggle();
            } else if lp == 1 {
                tv_open();
            } else if tv_is_open() {
                tv_close(None);
            }
        }
        TK_DESK_GO => {
            let old_d = VD_CUR.get();
            let n = w12_vd_step(old_d, VD_COUNT.get(), lp as i32);
            if tv_is_open() {
                if n != old_d {
                    vd_go(n, false);
                    if aether_core::anim::is_enabled() {
                        TV_SW_DIR.set(if n > old_d { 1 } else { -1 });
                        TV_SW_T0.set(Some(Instant::now()));
                    }
                    tv_relayout();
                    if aether_core::anim::is_enabled() {
                        tv_anim_kick();
                    }
                }
            } else if n != old_d {
                vd_go(n, true);
            } else {
                vd_hud();
            }
        }
        TK_DESK_NEW => {
            if tv_is_open() {
                vd_new(false);
                tv_relayout();
            } else {
                vd_new(true);
            }
        }
        TK_DESK_CLOSE => {
            if VD_COUNT.get() > 1 {
                vd_close(VD_CUR.get());
                if tv_is_open() {
                    tv_relayout();
                }
            }
        }
        TK_MOVE_WIN => {
            let fg = unsafe { GetForegroundWindow() };
            if fg.0.is_null() || !is_task_window(fg) {
                return;
            }
            let mut n = VD_CUR.get() + lp as i32;
            if n < 0 {
                return;
            }
            if n >= VD_COUNT.get() {
                if VD_COUNT.get() >= VD_MAX {
                    return;
                }
                n = VD_COUNT.get();
            }
            vd_move(fg, n);
            vd_go(n, true);
        }
        TK_GEST_UP => tv_open(),
        TK_GEST_DOWN => {
            if tv_is_open() {
                tv_close(None);
            } else {
                let _ = unsafe {
                    PostMessageW(Some(MSG.get()), WM_W12_SHELLKEY, WPARAM('D' as usize), LPARAM(0))
                };
            }
        }
        TK_VD_MOVE_TO => {
            for (h, d) in super::compat_vdesk::drain_moves() {
                vd_move(h, d);
            }
        }
        _ => {}
    }
}

/// Sends a task message (WM_W12_TASK) to the hidden message window; safe from the hook's thread.
pub(crate) fn tk_post(k: i32, lp: isize) {
    let _ = unsafe { PostMessageW(Some(TK_MSG.get()), WM_W12_TASK, WPARAM(k as usize), LPARAM(lp)) };
}

// ---------- Accessibility of the Alt+Tab panel (MSAA / IAccessible) ----------
// Child id 0 = the panel (LIST); children 1..=n = cards (LISTITEM) in the order of OV_ITEMS. Only in SWITCH mode. A
// client (e.g. a screen reader) gets it through WM_GETOBJECT.

const ACC_OBJID_CLIENT: i32 = -4;
const ACC_CHILDID_SELF: i32 = 0;
const ACC_ROLE_LIST: i32 = 0x21;
const ACC_ROLE_LISTITEM: i32 = 0x22;
const ACC_ST_SELECTED: i32 = 0x2;
const ACC_ST_FOCUSED: i32 = 0x4;
const ACC_ST_SELECTABLE: i32 = 0x0020_0000;
const ACC_ST_OFFSCREEN: i32 = 0x0001_0000;
const ACC_NAV_NEXT: i32 = 5;
const ACC_NAV_PREV: i32 = 6;
const ACC_NAV_FIRST: i32 = 7;
const ACC_NAV_LAST: i32 = 8;
const ACC_SELFLAG_TAKESELECTION: i32 = 2;
const ACC_EVT_SELECTION: u32 = 0x8006;

/// 0 = not tried yet, 1 = ready (STA), 2 = failed (the thread is an MTA already; accessibility is off).
static ACC_COM: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(0));

/// Enters an STA once for the UI thread. No CoUninitialize: the UI thread lives as long as the process.
fn ov_acc_com_ready() -> bool {
    if ACC_COM.get() == 0 {
        let ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        ACC_COM.set(if ok { 1 } else { 2 });
    }
    ACC_COM.get() == 1
}

/// A VARIANT with VT_I4.
fn acc_var_i4(v: i32) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: std::mem::ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_I4,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: VARIANT_0_0_0 { lVal: v },
            }),
        },
    }
}

/// The child id a client asks for. Anything but VT_I4 means the object itself (0).
fn acc_child_of(v: &VARIANT) -> i32 {
    unsafe {
        let inner = &v.Anonymous.Anonymous;
        if inner.vt == VT_I4 {
            inner.Anonymous.lVal
        } else {
            ACC_CHILDID_SELF
        }
    }
}

/// The number of children. Zero outside SWITCH mode.
fn acc_count() -> i32 {
    if OV_MODE.get() == OV_SWITCH {
        OV_ITEMS.borrow().len() as i32
    } else {
        0
    }
}

/// Does `c` mean the panel (0) or an existing card (1..=n)?
fn acc_ok(c: i32) -> bool {
    c == ACC_CHILDID_SELF || (c >= 1 && c <= acc_count())
}

fn acc_err() -> windows::core::Error {
    windows::core::Error::from(E_INVALIDARG)
}

/// The screen rectangle of child `c`: panel = OV_RC; card = OV_RC + the card's place in the window.
fn acc_rect(c: i32) -> Option<RECT> {
    if !acc_ok(c) {
        return None;
    }
    let base = OV_RC.get();
    if c == ACC_CHILDID_SELF {
        return Some(base);
    }
    let items = OV_ITEMS.borrow();
    let it = items.get((c - 1) as usize)?;
    Some(RECT {
        left: base.left + it.card.left,
        top: base.top + it.card.top,
        right: base.left + it.card.right,
        bottom: base.top + it.card.bottom,
    })
}

fn acc_name(c: i32) -> Option<String> {
    if c == ACC_CHILDID_SELF {
        return Some("App switcher".to_string());
    }
    if !acc_ok(c) {
        return None;
    }
    let items = OV_ITEMS.borrow();
    items.get((c - 1) as usize).map(sw_label)
}

/// The selected child as VT_I4 (from 1), or VT_EMPTY when there is none.
fn acc_sel_var() -> VARIANT {
    let s = OV_SEL.get();
    if s >= 0 && s < acc_count() {
        acc_var_i4(s + 1)
    } else {
        VARIANT::default()
    }
}

/// The IAccessible object of the Alt+Tab panel. It has no state: everything is read from OV_* when it is called.
#[windows::core::implement(IAccessible)]
struct OvAcc;

impl IDispatch_Impl for OvAcc_Impl {
    fn GetTypeInfoCount(&self) -> windows::core::Result<u32> {
        Ok(0)
    }
    fn GetTypeInfo(&self, _itinfo: u32, _lcid: u32) -> windows::core::Result<ITypeInfo> {
        Err(E_NOTIMPL.into())
    }
    fn GetIDsOfNames(
        &self,
        _riid: *const GUID,
        _rgsznames: *const PCWSTR,
        _cnames: u32,
        _lcid: u32,
        _rgdispid: *mut i32,
    ) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Invoke(
        &self,
        _dispidmember: i32,
        _riid: *const GUID,
        _lcid: u32,
        _wflags: DISPATCH_FLAGS,
        _pdispparams: *const DISPPARAMS,
        _pvarresult: *mut VARIANT,
        _pexcepinfo: *mut EXCEPINFO,
        _puargerr: *mut u32,
    ) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IAccessible_Impl for OvAcc_Impl {
    fn accParent(&self) -> windows::core::Result<IDispatch> {
        Err(E_NOTIMPL.into())
    }
    fn accChildCount(&self) -> windows::core::Result<i32> {
        Ok(acc_count())
    }
    fn get_accChild(&self, _varchild: &VARIANT) -> windows::core::Result<IDispatch> {
        Err(E_NOTIMPL.into())
    }
    fn get_accName(&self, varchild: &VARIANT) -> windows::core::Result<BSTR> {
        acc_name(acc_child_of(varchild)).map(BSTR::from).ok_or_else(acc_err)
    }
    fn get_accValue(&self, _varchild: &VARIANT) -> windows::core::Result<BSTR> {
        Err(E_NOTIMPL.into())
    }
    fn get_accDescription(&self, _varchild: &VARIANT) -> windows::core::Result<BSTR> {
        Err(E_NOTIMPL.into())
    }
    fn get_accRole(&self, varchild: &VARIANT) -> windows::core::Result<VARIANT> {
        let c = acc_child_of(varchild);
        if !acc_ok(c) {
            return Err(acc_err());
        }
        Ok(acc_var_i4(if c == ACC_CHILDID_SELF { ACC_ROLE_LIST } else { ACC_ROLE_LISTITEM }))
    }
    fn get_accState(&self, varchild: &VARIANT) -> windows::core::Result<VARIANT> {
        let c = acc_child_of(varchild);
        if !acc_ok(c) {
            return Err(acc_err());
        }
        if c == ACC_CHILDID_SELF {
            return Ok(acc_var_i4(0));
        }
        let mut st = ACC_ST_SELECTABLE;
        if OV_SEL.get() == c - 1 {
            st |= ACC_ST_SELECTED | ACC_ST_FOCUSED;
        }
        if let Some(r) = acc_rect(c) {
            let b = OV_RC.get();
            if r.right <= b.left || r.left >= b.right || r.bottom <= b.top || r.top >= b.bottom {
                st |= ACC_ST_OFFSCREEN;
            }
        }
        Ok(acc_var_i4(st))
    }
    fn get_accHelp(&self, _varchild: &VARIANT) -> windows::core::Result<BSTR> {
        Err(E_NOTIMPL.into())
    }
    fn get_accHelpTopic(&self, _pszhelpfile: *mut BSTR, _varchild: &VARIANT) -> windows::core::Result<i32> {
        Err(E_NOTIMPL.into())
    }
    fn get_accKeyboardShortcut(&self, _varchild: &VARIANT) -> windows::core::Result<BSTR> {
        Err(E_NOTIMPL.into())
    }
    fn get_accDefaultAction(&self, varchild: &VARIANT) -> windows::core::Result<BSTR> {
        let c = acc_child_of(varchild);
        if !acc_ok(c) {
            return Err(acc_err());
        }
        if c == ACC_CHILDID_SELF {
            return Err(E_NOTIMPL.into());
        }
        Ok(BSTR::from("Select"))
    }
    fn accFocus(&self) -> windows::core::Result<VARIANT> {
        Ok(acc_sel_var())
    }
    fn accSelection(&self) -> windows::core::Result<VARIANT> {
        Ok(acc_sel_var())
    }
    fn accSelect(&self, flagsselect: i32, varchild: &VARIANT) -> windows::core::Result<()> {
        let c = acc_child_of(varchild);
        if (flagsselect & ACC_SELFLAG_TAKESELECTION) == 0 || c < 1 || !acc_ok(c) {
            return Err(acc_err());
        }
        sw_select(c - 1);
        if OV_SHOWN.get() {
            ov_render();
        }
        Ok(())
    }
    fn accLocation(
        &self,
        pxleft: *mut i32,
        pytop: *mut i32,
        pcxwidth: *mut i32,
        pcyheight: *mut i32,
        varchild: &VARIANT,
    ) -> windows::core::Result<()> {
        let r = acc_rect(acc_child_of(varchild)).ok_or_else(acc_err)?;
        unsafe {
            if !pxleft.is_null() {
                *pxleft = r.left;
            }
            if !pytop.is_null() {
                *pytop = r.top;
            }
            if !pcxwidth.is_null() {
                *pcxwidth = r.right - r.left;
            }
            if !pcyheight.is_null() {
                *pcyheight = r.bottom - r.top;
            }
        }
        Ok(())
    }
    fn accNavigate(&self, navdir: i32, varstart: &VARIANT) -> windows::core::Result<VARIANT> {
        let c = acc_child_of(varstart);
        if !acc_ok(c) {
            return Err(acc_err());
        }
        let n = acc_count();
        let r = match navdir {
            ACC_NAV_FIRST if c == ACC_CHILDID_SELF && n > 0 => acc_var_i4(1),
            ACC_NAV_LAST if c == ACC_CHILDID_SELF && n > 0 => acc_var_i4(n),
            ACC_NAV_NEXT if c >= 1 && c < n => acc_var_i4(c + 1),
            ACC_NAV_PREV if c > 1 => acc_var_i4(c - 1),
            _ => VARIANT::default(),
        };
        Ok(r)
    }
    fn accHitTest(&self, xleft: i32, ytop: i32) -> windows::core::Result<VARIANT> {
        let b = OV_RC.get();
        if OV_MODE.get() != OV_SWITCH || !ov_pt_in(&b, xleft, ytop) {
            return Ok(VARIANT::default());
        }
        let (hi, _) = ov_hit_item(xleft - b.left, ytop - b.top);
        Ok(if hi >= 0 { acc_var_i4(hi + 1) } else { acc_var_i4(ACC_CHILDID_SELF) })
    }
    fn accDoDefaultAction(&self, varchild: &VARIANT) -> windows::core::Result<()> {
        let c = acc_child_of(varchild);
        if !acc_ok(c) {
            return Err(acc_err());
        }
        if c == ACC_CHILDID_SELF {
            return Err(E_NOTIMPL.into());
        }
        OV_SEL.set(c - 1);
        at_reset_active();
        sw_commit(0);
        Ok(())
    }
    fn put_accName(&self, _varchild: &VARIANT, _szname: &BSTR) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn put_accValue(&self, _varchild: &VARIANT, _szvalue: &BSTR) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }
}

/// Answers WM_GETOBJECT for the panel's client object. None = not handled (passed on to DefWindowProcW).
fn ov_wm_getobject(wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if OV_MODE.get() != OV_SWITCH || lp.0 as i32 != ACC_OBJID_CLIENT || !ov_acc_com_ready() {
        return None;
    }
    let acc: IAccessible = OvAcc.into();
    Some(unsafe { LresultFromObject(&IAccessible::IID, wp, &acc) })
}

/// Tells accessibility clients that another card is selected (EVENT_OBJECT_SELECTION). Don't call it while a RefCell
/// is borrowed mutably: a client can call back through WM_GETOBJECT.
fn ov_acc_sel_changed() {
    let ui = OV_UI.get();
    if OV_MODE.get() != OV_SWITCH || !OV_SHOWN.get() || ui.0.is_null() {
        return;
    }
    let sel = OV_SEL.get();
    if sel < 0 {
        return;
    }
    unsafe { NotifyWinEvent(ACC_EVT_SELECTION, ui, ACC_OBJID_CLIENT, sel + 1) };
}

/// window procedure of the class `AetherRSTasks` (message window, overlay UI, click-through layers, HUD).
unsafe extern "system" fn tk_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_GETOBJECT && h == OV_UI.get() {
        if let Some(r) = ov_wm_getobject(wp, lp) {
            return r;
        }
    }
    match m {
        WM_NCHITTEST => {
            if h == OV_TH.get() || h == OV_BG.get() || h == HUD.get() {
                return LRESULT(HTTRANSPARENT as isize); // clicks pass through to OV_UI
            }
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let _ = unsafe { ValidateRect(Some(h), None) };
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_MOUSEMOVE | WM_LBUTTONUP | WM_MBUTTONUP | WM_RBUTTONUP => {
            if h == OV_UI.get() {
                let x = (lp.0 & 0xFFFF) as i16 as i32; // GET_X_LPARAM
                let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32; // GET_Y_LPARAM
                ov_mouse(m, x, y);
            }
            return LRESULT(0);
        }
        WM_CHAR => {
            if h == OV_UI.get() && OV_MODE.get() == OV_TV && TV_RENAME_IDX.get() >= 0 {
                let ch = wp.0 as u16;
                let mut buf = TV_RENAME_BUF.borrow_mut();
                if crate::text_edit::typed("tv-rename", &mut buf, ch, 48) {
                    drop(buf);
                    ov_render();
                }
            }
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            if TV_DRAG_ITEM.get() >= 0 {
                TV_DRAG_ITEM.set(-1);
                TV_DRAG_ON.set(false);
                ov_render();
            }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            if h == OV_UI.get() && OV_MODE.get() == OV_SWITCH {
                let up = ((wp.0 >> 16) & 0xFFFF) as u16 as i16 > 0;
                sw_step(if up { -1 } else { 1 }, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            if h == OV_UI.get() {
                OV_TRACK.set(false);
                OV_HOT.set(-1);
                OV_DK_HOT.set(-1);
                ov_render();
            }
            return LRESULT(0);
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if h == OV_UI.get() {
                tv_key(wp.0 as u16);
            }
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            if h == OV_UI.get() && (wp.0 & 0xFFFF) as u32 == WA_INACTIVE && OV_MODE.get() == OV_TV {
                tk_post(TK_TASKVIEW, 2);
            }
            return LRESULT(0);
        }
        WM_W12_WALL => {
            desk_wall_apply(wp, HBITMAP(lp.0 as *mut std::ffi::c_void));
            return LRESULT(0);
        }
        WM_W12_TASK => {
            tk_task(wp.0 as i32, lp.0);
            return LRESULT(0);
        }
        WM_TIMER => {
            // The timers are always set on TK_MSG, so they are removed from there.
            let id = wp.0;
            aether_core::anim::beat_end(TK_MSG.get(), id);
            if id == TKT_SWSHOW as usize {
                sw_show();
            } else if id == TKT_SWFADE as usize {
                sw_fade_tick();
            } else if id == TKT_SWGLIDE as usize {
                sw_glide_tick();
            } else if id == TKT_SWOUT as usize {
                sw_out_tick();
            } else if id == TKT_FOCUS as usize {
                vd_focus_now();
            } else if id == TKT_HUD as usize {
                let hud = HUD.get();
                if !hud.0.is_null() {
                    let _ = unsafe { DestroyWindow(hud) };
                    HUD.set(ov_null());
                }
                if OV_MODE.get() == OV_NONE {
                    release_mem();
                    trim_soon();
                }
            } else if id == TKT_TVREBUILD as usize {
                tv_relayout();
            } else if id == TKT_TVANIM as usize {
                tv_anim_tick();
            }
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// Registers the class and makes the hidden message window.
fn tk_create() {
    // SAFETY: WNDCLASSEXW is plain data; zero means None/null for every pointer and handle.
    let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.style = CS_DBLCLKS;
    wc.lpfnWndProc = Some(tk_proc);
    wc.hInstance = HI.get();
    wc.lpszClassName = w!("AetherRSTasks");
    // SAFETY: IDC_ARROW is a system cursor.
    if let Ok(cur) = unsafe { LoadCursorW(None, IDC_ARROW) } {
        wc.hCursor = cur;
    }
    // Fails when an earlier shell mode registered the class already, which is fine.
    let _ = unsafe { RegisterClassExW(&wc) };
    let tk = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("AetherRSTasks"),
            w!(""),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(HI.get()),
            None,
        )
    }
    .unwrap_or_default();
    TK_MSG.set(tk);
}

/// `TasksStart`: the message window, then the virtual desktop state, wallpaper and gestures.
pub fn tasks_start() {
    if !TK_MSG.get().0.is_null() {
        return;
    }
    tk_create();
    vd_recover();
    vd_scan();
    desk_wall_load();
    gest_start(); // touchpad gestures: nothing happens with [gestures] enabled=0 or without a touchpad
}

/// stops gestures, closes the overlay, shows hidden windows again, then cleans up.
pub fn tasks_stop() {
    gest_stop(); // first, so that no new gesture arrives meanwhile
    ov_close();
    let n = VD_N.get().max(0) as usize;
    {
        let mut vd = VD.borrow_mut();
        for i in 0..n {
            if vd[i].hid {
                let _ = unsafe { ShowWindowAsync(vd[i].h, SW_SHOWNA) };
                vd[i].hid = false;
            }
        }
    }
    VD_N.set(0);
    VD_COUNT.set(1);
    VD_CUR.set(0);
    vd_save(); // without hidden entries the file vdesk-hidden is deleted
    WALL_GEN.fetch_add(1, Ordering::SeqCst); // a wallpaper that arrives late is ignored (desk_wall_apply)
    AT_STATE.set(W12AltTab::default());
    let hud = HUD.get();
    if !hud.0.is_null() {
        let _ = unsafe { DestroyWindow(hud) };
        HUD.set(ov_null());
    }
    let tk = TK_MSG.get();
    if !tk.0.is_null() {
        let _ = unsafe { DestroyWindow(tk) };
        TK_MSG.set(ov_null());
    }
}

/// called from the keyboard hook (its own thread); only reads state and posts WM_W12_TASK. Result: 0 = pass, 1 =
/// swallow, 2 = swallow + a Win combination (the caller makes sure that Start doesn't open).
pub fn tasks_key(k: &KBDLLHOOKSTRUCT, wp: usize, win_down: bool) -> i32 {
    if TK_MSG.get().0.is_null() {
        return 0;
    }
    let vk = k.vkCode;
    let down = wp == WM_KEYDOWN as usize || wp == WM_SYSKEYDOWN as usize;
    // SAFETY: GetAsyncKeyState only reads the state of a key.
    let ctrl = unsafe { GetAsyncKeyState(VK_CONTROL.0 as i32) } < 0;
    let shift = unsafe { GetAsyncKeyState(VK_SHIFT.0 as i32) } < 0;
    let alt = (k.flags.0 & LLKHF_ALTDOWN.0) != 0;
    if win_down && down {
        let a = w12_win_task_key(vk, ctrl, shift, alt);
        if a != W12WK_NONE {
            match a {
                W12WK_TASKVIEW => tk_post(TK_TASKVIEW, 0),
                W12WK_DESK_PREV => tk_post(TK_DESK_GO, -1),
                W12WK_DESK_NEXT => tk_post(TK_DESK_GO, 1),
                W12WK_DESK_NEW => tk_post(TK_DESK_NEW, 0),
                W12WK_DESK_CLOSE => tk_post(TK_DESK_CLOSE, 0),
                W12WK_MOVE_PREV => tk_post(TK_MOVE_WIN, -1),
                W12WK_MOVE_NEXT => tk_post(TK_MOVE_WIN, 1),
                _ => {}
            }
            return 2;
        }
    }
    let mut st = AT_STATE.get();
    // Correct the Alt state when its release was missed (e.g. Alt+Tab open, then the screen was locked), so that the
    // next keys aren't swallowed and the panel doesn't stay open.
    if (st.state == 1 || st.state == 2)
        && !w12_is_alt_vk(vk)
        && unsafe { GetAsyncKeyState(0x12) } >= 0
    {
        if st.state == 1 {
            tk_post(TK_SW_CANCEL, 0);
        }
        st.state = 0;
    }
    let alt_vk = st.alt_vk; // read it first: w12_alt_tab_key resets the state on COMMIT
    let a = w12_alt_tab_key(&mut st, vk, down, alt, shift, ctrl);
    AT_STATE.set(st);
    match a {
        W12AT_STEP_FWD => tk_post(TK_SW_STEP, 1),
        W12AT_STEP_BACK => tk_post(TK_SW_STEP, -1),
        W12AT_UP => tk_post(TK_SW_STEP, SW_VSTEP_UP),
        W12AT_DOWN => tk_post(TK_SW_STEP, SW_VSTEP_DOWN),
        W12AT_CANCEL => tk_post(TK_SW_CANCEL, 0),
        W12AT_COMMIT => tk_post(TK_SW_COMMIT, alt_vk as isize),
        _ => {}
    }
    if a == W12AT_PASS {
        0
    } else {
        1
    }
}

/// Offscreen pictures of the Alt+Tab styles with made-up windows (debug builds; see `widgets_preview`).
/// Live previews are drawn by Windows and stay empty here.
#[cfg(debug_assertions)]
pub fn switcher_preview(dir: &str, light: bool) {
    let sys = std::env::var("SystemRoot").unwrap_or_default();
    let bin = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_string_lossy().into_owned())).unwrap_or_default();
    let mut apps = Vec::new();
    for (name, exe) in [
        ("Notepad", format!("{bin}\\aethernotepad.exe")),
        ("Files", format!("{bin}\\aetherfiles.exe")),
        ("Calculator", format!("{bin}\\aethercalc.exe")),
        ("Command Prompt", format!("{sys}\\System32\\cmd.exe")),
        ("Settings", format!("{bin}\\aethersettings.exe")),
        ("Photos", format!("{bin}\\aetherphotos.exe")),
        ("Clock", format!("{bin}\\aetherclock.exe")),
    ] {
        apps.push(App { name: name.into(), exe, ..Default::default() });
    }
    *APPS.borrow_mut() = apps;
    let Ok(h) = (unsafe {
        CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("STATIC"), w!(""), WS_POPUP, 0, 0, 10, 10, None, None, Some(HI.get()), None)
    }) else {
        return;
    };
    OV_UI.set(h);
    OV_MODE.set(OV_SWITCH);
    OV_SHOWN.set(true);
    let titles = ["Shopping list.txt", "Downloads", "Calculator", "Build output", "Widgets", "Harbour sketch.png", "Focus sessions"];
    for (style, tag) in [(1, "icons"), (2, "reel"), (3, "carousel"), (4, "list"), (0, "previews")] {
        ALT_STYLE.set(style);
        let items = titles
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let mut it = ov_item_new(ov_null());
                it.app = i as i32;
                it.asp = 1.6;
                for (d, c) in it.title.iter_mut().zip(t.encode_utf16()) {
                    *d = c;
                }
                it
            })
            .collect();
        *OV_ITEMS.borrow_mut() = items;
        OV_SEL.set(1);
        for (sub, pos) in [("", 1.0f32), ("-rolling", 1.5)] {
            if pos != 1.0 && !alt::scrolls(style) {
                continue;
            }
            SW_POS.set(pos);
            let (mw, mh) = (1920.0, 1200.0);
            let (w, hh) = sw_layout(mw, mh);
            OV_RC.set(ov_rc(0, 0, w.round() as i32, hh.round() as i32));
            sw_load_icons();
            SW_ALPHA.set(255);
            SW_ENTER.set(1.0);
            ov_render_switch();
            let name = format!("{}-alttab-{tag}{sub}.bmp", if light { "l" } else { "d" });
            super::notch::preview_save(&std::path::Path::new(dir).join(name), w.round() as i32, hh.round() as i32);
        }
    }
    OV_MODE.set(OV_NONE);
    OV_ITEMS.borrow_mut().clear();
    OV_UI.set(ov_null());
    let _ = unsafe { DestroyWindow(h) };
}

/// Opens every Alt+Tab style over three real windows and moves through them (`aetherwidgets.exe --selftest`).
#[cfg(debug_assertions)]
pub fn switcher_selftest(pump: &dyn Fn(u64)) -> bool {
    tk_create(); // only the window: the virtual desktop state belongs to the running shell
    // The switcher skips its own process, so the windows belong to another one.
    let Some(mut other) = std::env::current_exe().ok().and_then(|p| std::process::Command::new(p).arg("--selftest-windows").spawn().ok()) else {
        return false;
    };
    pump(1200);
    let mut ok = true;
    for style in 0..=alt::STYLE_LAST {
        for anim in [alt::ANIM_AUTO, alt::ANIM_SLIDE, alt::ANIM_ZOOM, alt::ANIM_NONE] {
            ALT_STYLE.set(style);
            ALT_ANIM.set(anim);
            sw_step(1, false);
            let n = OV_ITEMS.borrow().len();
            pump(60);
            for _ in 0..4 {
                sw_step(1, false);
                pump(25);
            }
            sw_step(-1, false);
            sw_vstep(true);
            sw_vstep(false);
            pump(350);
            let (sel, pos, e) = (OV_SEL.get(), SW_POS.get(), SW_ENTER.get());
            let rc = OV_RC.get();
            let mut wr = RECT::default();
            let _ = unsafe { GetWindowRect(OV_UI.get(), &mut wr) };
            let settled = SW_ROLL.get().is_none() && e >= 1.0 && SW_ALPHA.get() == 255 && wr.left == rc.left && wr.top == rc.top;
            let at = !alt::scrolls(style) || pos == sel as f32;
            let thumbs = OV_ITEMS.borrow().iter().filter(|i| i.th != 0 && i.live).count();
            let want = if matches!(style, alt::STYLE_ICONS | alt::STYLE_LIST) { 0 } else { n };
            let good = n > 0 && OV_SHOWN.get() && settled && at && thumbs == want;
            ok &= good;
            if !good || anim == alt::ANIM_AUTO {
                println!("{} alt+tab style {style} anim {anim}: {n} cards, {thumbs} previews, selected {sel}, at {pos}, settled {settled}", if good { "ok  " } else { "FAIL" });
            }
            ov_close();
            pump(20);
        }
    }
    let _ = other.kill();
    ok
}

/// The other half of `switcher_selftest`: three plain windows for half a minute.
#[cfg(debug_assertions)]
pub fn selftest_windows() {
    for i in 0..3 {
        let t = to_wide_z(&format!("Test window {i}"));
        let st = windows::Win32::UI::WindowsAndMessaging::WS_OVERLAPPEDWINDOW | WS_VISIBLE;
        let _ = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), pcw(&t), st, 100 * i, 80 * i, 700, 450, None, None, None, None) };
    }
    let end = Instant::now() + std::time::Duration::from_secs(30);
    let mut m = windows::Win32::UI::WindowsAndMessaging::MSG::default();
    while Instant::now() < end {
        while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&m) };
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
