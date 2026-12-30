//! Shell mode: Alt+Tab (SWITCH) and Task View (TV). Three windows are made when it opens and destroyed afterwards:
//! OV_BG (wallpaper, only Task View), OV_UI (layered, takes mouse and keyboard), OV_TH (DWM thumbnails, clicks pass
//! through, on top).
use aether_core::few::SortFew;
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
    let groups = crate::features::snap::groups::snap_groups(&zorder);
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
    group_cards.sort_few_by(|a, b| b.0.cmp(&a.0));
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
    if let Some(live_we) = crate::features::wallpaper::stack::primary_live_container() {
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

/// Compute the floating miniature `(card_rect, thumb_rect)` following the pointer 1:1 while
/// dragging a Task View window card toward a Virtual Desktop.
fn tv_drag_rects(it: &OvItem, cur: POINT) -> (RECT, RECT) {
    let orig_w = (it.card.right - it.card.left).max(1) as f32;
    let orig_h = (it.card.bottom - it.card.top).max(1) as f32;
    let asp = (orig_w / orig_h).clamp(0.85, 2.2);
    let w = (orig_w * 0.56).clamp(sf(168.0), sf(256.0));
    let h = (w / asp).clamp(sf(108.0), sf(172.0));
    let l = (cur.x as f32 - w * 0.5).round() as i32;
    let t = (cur.y as f32 - h * 0.5).round() as i32;
    let r = l + w.round() as i32;
    let b = t + h.round() as i32;
    let pad = s(6.0);
    let hdr = s(26.0);
    let card = ov_rc(l, t, r, b);
    let thumb = ov_rc(l + pad, t + hdr, (r - pad).max(l + pad + 1), (b - pad).max(t + hdr + 1));
    (card, thumb)
}

/// Re-register the dragged window's DWM thumbnail last on `OV_TH` so DWM composites it above all
/// other window and desktop thumbnails during live dragging.
fn tv_bring_drag_thumb_top(idx: i32) {
    if idx < 0 {
        return;
    }
    let th_hwnd = OV_TH.get();
    if th_hwnd.0.is_null() {
        return;
    }
    let mut items = OV_ITEMS.borrow_mut();
    let Some(it) = items.get_mut(idx as usize) else { return };
    if it.h.0.is_null() || it.th == 0 {
        return;
    }
    let _ = unsafe { DwmUnregisterThumbnail(it.th) };
    it.th = 0;
    if let Ok(v) = unsafe { DwmRegisterThumbnail(th_hwnd, it.h) } {
        it.th = v;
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

    let dragging = TV_DRAG_ON.get();
    let drag_idx = TV_DRAG_ITEM.get();
    let drag_cur = TV_DRAG_CUR.get();
    let items = OV_ITEMS.borrow();
    for (i, it) in items.iter().enumerate() {
        if it.th == 0 {
            continue;
        }
        if dragging && i as i32 == drag_idx {
            let (_fc, ft) = tv_drag_rects(it, drag_cur);
            ov_thumb_props_alpha(it.th, ft, None, true, true, 236);
            continue;
        }
        let (_, _, sc, dy, dx, af) = tv_anim_params(i);
        let mul = if dragging { 0.88 } else { 1.0 };
        let a = (af * mul * 255.0).round().clamp(0.0, 255.0) as u8;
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

                // Active desktop glowing accent ring, or live drop-target highlight during window drag.
                let drop_target = TV_DRAG_ON.get() && is_hot && !is_cur;
                if drop_target {
                    fill_rr(
                        r.left as f32 + 1.0,
                        r.top as f32 + 1.0,
                        r.right as f32 - 1.0,
                        r.bottom as f32 - 1.0,
                        sf(11.0),
                        c.accent_soft,
                        0.85,
                    );
                    let rr = ov_rr(
                        r.left as f32 + 1.0,
                        r.top as f32 + 1.0,
                        r.right as f32 - 1.0,
                        r.bottom as f32 - 1.0,
                        sf(11.0),
                    );
                    set_color(c.accent, 1.0);
                    ov_outline(&rr, sf(2.6));
                    // Floating "Move here" pill centered in the preview area.
                    let pw = sf(96.0).min((pv_r - pv_l - sf(8.0)).max(sf(64.0)));
                    let ph = sf(24.0);
                    let px = (pv_l + pv_r - pw) * 0.5;
                    let py = (pv_t + pv_b - ph) * 0.5;
                    fill_rr(px, py, px + pw, py + ph, ph * 0.5, c.accent, 0.96);
                    text(
                        "Move here",
                        TF_SS.borrow().as_ref(),
                        px,
                        py,
                        px + pw,
                        py + ph,
                        rgba(255, 255, 255, 1.0),
                        1.0,
                    );
                } else if is_cur {
                    let rr = ov_rr(
                        r.left as f32 + 1.0,
                        r.top as f32 + 1.0,
                        r.right as f32 - 1.0,
                        r.bottom as f32 - 1.0,
                        sf(11.0),
                    );
                    set_color(c.accent, 1.0);
                    ov_outline(&rr, sf(2.2));
                } else if TV_DRAG_ON.get() {
                    let rr = ov_rr(
                        r.left as f32 + 1.0,
                        r.top as f32 + 1.0,
                        r.right as f32 - 1.0,
                        r.bottom as f32 - 1.0,
                        sf(11.0),
                    );
                    set_color(c.accent, 0.45);
                    ov_outline(&rr, sf(1.4));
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
                let drop_new = TV_DRAG_ON.get() && is_hot;
                if drop_new {
                    fill_rr(
                        r.left as f32 + 1.0,
                        r.top as f32 + 1.0,
                        r.right as f32 - 1.0,
                        r.bottom as f32 - 1.0,
                        sf(11.0),
                        c.accent_soft,
                        0.90,
                    );
                }
                let rr = ov_rr(
                    r.left as f32 + 1.0,
                    r.top as f32 + 1.0,
                    r.right as f32 - 1.0,
                    r.bottom as f32 - 1.0,
                    sf(11.0),
                );
                set_color(
                    if is_hot || TV_DRAG_ON.get() { c.accent } else { c.line },
                    if drop_new { 1.0 } else if TV_DRAG_ON.get() { 0.55 } else { 0.8 },
                );
                ov_outline(&rr, if drop_new { sf(2.6) } else { sf(1.2) });
                glyph(
                    0xE710,
                    TF_GLYPH.borrow().as_ref(),
                    (r.left + r.right) as f32 / 2.0,
                    (r.top + r.bottom) as f32 / 2.0 - sf(12.0),
                    sf(18.0),
                    if is_hot { c.accent } else { c.text },
                    1.0,
                );
                let tf_new = if drop_new { TF_SS.borrow() } else { TF_SC.borrow() };
                text(
                    if drop_new { "Move to New desktop" } else { "New desktop" },
                    tf_new.as_ref(),
                    r.left as f32 + sf(4.0),
                    r.bottom as f32 - sf(30.0),
                    r.right as f32 - sf(4.0),
                    r.bottom as f32 - sf(6.0),
                    if drop_new { c.accent } else { c.text },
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
    let tv_drag_on = mode == OV_TV && TV_DRAG_ON.get();
    let tv_drag_idx = TV_DRAG_ITEM.get();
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
        // When this card is actively lifted and dragged, render a subtle ghost placeholder in its
        // original grid slot so the user clearly sees where it came from.
        if tv_drag_on && i as i32 == tv_drag_idx {
            fill_rr(cr.left as f32, cr.top as f32, cr.right as f32, cr.bottom as f32, sf(10.0), panel, 0.24 * af);
            let rr = ov_rr(
                cr.left as f32 + 1.0,
                cr.top as f32 + 1.0,
                cr.right as f32 - 1.0,
                cr.bottom as f32 - 1.0,
                sf(10.0),
            );
            set_color(c.accent, 0.48 * af);
            ov_outline(&rr, sf(1.5));
            continue;
        }
        let is_sel = i as i32 == sel && !tv_drag_on;
        let hv = i as i32 == hot_i && !tv_drag_on;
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
    // Live floating drag card following the pointer 1:1 (paired with its live DWM thumbnail on OV_TH).
    if tv_drag_on && tv_drag_idx >= 0 && (tv_drag_idx as usize) < items_n {
        let it = OV_ITEMS.borrow()[tv_drag_idx as usize];
        let (fc, ft) = tv_drag_rects(&it, TV_DRAG_CUR.get());
        // Soft elevated drop shadow
        for (pad, a) in [(sf(10.0), 0.14), (sf(5.0), 0.22)] {
            fill_rr(
                fc.left as f32 - pad,
                fc.top as f32 - pad * 0.5 + sf(4.0),
                fc.right as f32 + pad,
                fc.bottom as f32 + pad + sf(4.0),
                sf(14.0),
                rgba(0, 0, 0, a),
                1.0,
            );
        }
        fill_rr(fc.left as f32, fc.top as f32, fc.right as f32, fc.bottom as f32, sf(11.0), panel, 0.96);
        let rr = ov_rr(
            fc.left as f32 + 1.0,
            fc.top as f32 + 1.0,
            fc.right as f32 - 1.0,
            fc.bottom as f32 - 1.0,
            sf(11.0),
        );
        set_color(c.accent, 0.95);
        ov_outline(&rr, sf(2.0));

        let mut tx = fc.left as f32 + sf(8.0);
        if it.app >= 0 {
            if let Some(app) = APPS.borrow_mut().get_mut(it.app as usize) {
                draw_icon_at(&mut app.icon, tx, fc.top as f32 + sf(6.0), sf(14.0), 1.0);
            }
            tx += sf(20.0);
        }
        let title = ov_title(&it.title);
        text(
            &title,
            TF_S.borrow().as_ref(),
            tx,
            fc.top as f32 + sf(2.0),
            fc.right as f32 - sf(8.0),
            fc.top as f32 + sf(24.0),
            c.text,
            1.0,
        );
        if it.th == 0 {
            fill_rr(ft.left as f32, ft.top as f32, ft.right as f32, ft.bottom as f32, sf(6.0), hot, 1.0);
            let sz = sf(34.0);
            if it.app >= 0 {
                if let Some(app) = APPS.borrow_mut().get_mut(it.app as usize) {
                    draw_icon_at(
                        &mut app.icon,
                        ((ft.left + ft.right) as f32 - sz) * 0.5,
                        ((ft.top + ft.bottom) as f32 - sz) * 0.5,
                        sz,
                        1.0,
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
    TV_DRAG_ITEM.set(-1);
    TV_DRAG_ON.set(false);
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


include!("alttab.rs");
include!("taskview.rs");
include!("uia_tests.rs");
