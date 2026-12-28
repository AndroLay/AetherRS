// The taskbar's model and layout: media, items and pills.

use super::prelude::*;

use std::cell::{Cell, RefCell};

use windows::core::Interface;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::bar_plan::Part;
use crate::log::log;
use crate::sync::SyncCell;

use super::core_c1::{decode_art_bytes, icon_free, kill_timer, s, set_timer, sf, wstr_eq, MEDIA};
use super::media_worker;
use super::notch::notch_invalidate;
use super::state::{
    ART_PX, BAR_H, BAR_H_SEG, BAR_H_SMALL, G_COUNT, MAXITEMS, MAXPILLS, MODE, MODE_DOCK, MSG, NITEMS, P_CAL, P_SYS,
    SLOT, SLOT_SMALL, SMALL, TRAY_SLOT, TRAY_SLOT_SMALL, T_MEDIA, WG_SCALE,
};
use super::core_c1::{measure_text, APPS, SEARCH, TRAY_CLOCK};
use super::state::{
    DATE, DATE_SHORT, DESK_LAYER, DESK_Z_DIRTY, FG_VALID, FLY_OPEN, GAP, G_CENTER, G_LEFT, G_NOTE,
    G_RIGHT, G_TRAY, HAS_BAT, IT_APP, IT_BAT, IT_BELL, IT_CHEV, IT_CLOCK, IT_MEDIA_MAIN,
    IT_MEDIA_NEXT, IT_MEDIA_PLAY, IT_MEDIA_PREV, IT_NET, IT_SEARCH, IT_START, IT_TASKVIEW,
    IT_TCLOCK, IT_USB, IT_VOL, MARGIN_B, MODE_CLASSIC, MODE_SEGMENTED, NBOTTOM, PANEL_OPEN,
    PEEK, PILL_PAD, POP_OPEN, P_CLOCK, P_MEDIA, P_TOP, QUIET, TF_B, TF_HUGE, TF_SS, TF_TRAY, TF_TZ,
    TF_XS, TIME, TIME_TZ, TZ, USB_COUNT,
};
use windows::core::{w, PCWSTR};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetClassNameW, GetSystemMetrics, GetWindow, GetWindowLongPtrW, SetWindowPos,
    GWL_EXSTYLE, GW_HWNDPREV, HWND_BOTTOM, HWND_TOP, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, WS_EX_TOPMOST,
};
use windows::core::BOOL;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, ShowWindow, HWND_TOPMOST, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE,
};
use super::core_c1::{
    add_running_app, is_task_window, match_app, w12_invalidate, window_identity, WC,
};
use super::state::{
    DRAG_CAND, DRAG_ITEM, DRAG_ON, FULLSCREEN, FULLSCREEN_START_PEEK, HOT, MAXW, QUITTING, T_ANIM,
};
use crate::ui_logic::w12_should_show_pill;

use super::core_c1::{
    d2d_bitmap_bgra, draw_icon_at, fill_rr, glyph, icon_bitmap, rf, rgba, set_color, src_px,
    tile_margin, Icon, PALETTE, WIFI_Q,
};
use super::state::{
    BAT, BR, CHARGING, D2D, LIGHT, MUTE, NET, NET_BOTH, NET_ETH, NET_WIFI, RT, RT_GEN, START_BRUSH,
    TF_GLYPH, TF_GLYPH_MD, VOL, WIC,
};
use windows::Win32::Graphics::Imaging::{
    GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory, IWICPalette,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
};
// `Vec2` and `Mat32` have the same fields and order as `windows_numerics::Vector2` and `Matrix3x2`. Vectors are
// converted for the Direct2D API with `nv2!` (transmute; the compiler checks the size), matrices with a pointer cast.
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1Brush, ID2D1Geometry, ID2D1StrokeStyle, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_ROUNDED_RECT,
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Vec2 {
    pub X: f32,
    pub Y: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Mat32 {
    pub M11: f32,
    pub M12: f32,
    pub M21: f32,
    pub M22: f32,
    pub M31: f32,
    pub M32: f32,
}

/// Turns a local `Vec2` into the `windows_numerics::Vector2` that Direct2D wants (same layout, 8 bytes). Has to be
/// called inside an `unsafe` block.
macro_rules! nv2 {
    ($v:expr) => {{
        let v: Vec2 = $v;
        windows_numerics::Vector2 { X: v.X, Y: v.Y }
    }};
}

// ---- items and pills ----

/// `ty`, because `type` is a Rust keyword.
#[derive(Clone, Copy, Default)]
pub struct Item {
    pub ty: i32,
    pub app: i32,
    pub group: i32,
    pub pill: i32,
    pub x: f32,
    pub w: f32,
    pub hov: f32,
    pub dx: f32,
    pub act: f32,
}

#[derive(Clone, Copy, Default)]
pub struct Pill {
    pub h: HWND,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub ht: i32,
    pub want: bool,
    pub shown: bool,
    pub topped: bool,
    pub applied: RECT,
}

/// Has MAXITEMS entries after `items_ensure()`; `NITEMS` says how many are in use.
pub static ITEMS: SyncCell<RefCell<Vec<Item>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Has MAXPILLS entries after `pills_ensure()`.
pub static PILLS: SyncCell<RefCell<Vec<Pill>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Makes sure that `ITEMS` has MAXITEMS entries. Call it before indexing `ITEMS`; calling it again does nothing.
pub fn items_ensure() {
    let mut v = ITEMS.borrow_mut();
    if v.len() < MAXITEMS as usize {
        v.resize(MAXITEMS as usize, Item::default());
    }
}

/// Makes sure that `PILLS` has MAXPILLS entries. Call it before indexing `PILLS`; calling it again does nothing.
pub fn pills_ensure() {
    let mut v = PILLS.borrow_mut();
    if v.len() < MAXPILLS as usize {
        v.resize(MAXPILLS as usize, Pill::default());
    }
}

// ---- media  ----

/// Lines written to the media log so far.
static S_LINES: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

/// When the shell ends: the GSMTC worker stops and the state is emptied.
pub fn media_clear() {
    media_worker::stop();
    let had = MEDIA.borrow().has;
    if had {
        {
            let mut m = MEDIA.borrow_mut();
            m.has = false;
            m.title[0] = 0;
            m.artist[0] = 0;
            m.src[0] = 0;
            m.status = 0;
            m.art_seq = 0;
            icon_free(&mut m.art);
        }
        media_changed();
    }
}

/// Makes sure that the GSMTC worker (media_worker.rs) runs and takes over the snapshot that is there. T_MEDIA stops
/// once the worker runs; when its thread couldn't start, T_MEDIA (3 s) tries again.
pub fn media_tick() {
    if media_worker::start(MSG.get()) {
        kill_timer(T_MEDIA);
    }
    media_apply();
}

fn wide_into(s: &str, out: &mut [u16]) {
    if out.is_empty() {
        return;
    }
    let mut n = 0usize;
    for c in s.encode_utf16() {
        if n + 1 >= out.len() {
            break;
        }
        out[n] = c;
        n += 1;
    }
    out[n] = 0;
}

/// Takes over the GSMTC worker's snapshot into `MEDIA` (from WM_W12_MEDIAEV through `media_event`). A change of
/// title, artist, state or cover: new layout + notch. Only the timeline: the notch is drawn again.
pub fn media_apply() {
    let Some(sn) = media_worker::take() else {
        return;
    };
    let mut meta = false;
    let mut tl = false;
    {
        let mut m = MEDIA.borrow_mut();
        if !sn.has {
            if m.has {
                m.has = false;
                m.title[0] = 0;
                m.artist[0] = 0;
                m.src[0] = 0;
                m.status = 0;
                m.art_seq = 0;
                icon_free(&mut m.art);
                meta = true;
            }
        } else {
            let mut t = [0u16; 200];
            let mut a = [0u16; 200];
            let mut src = [0u16; 256];
            wide_into(&sn.title, &mut t);
            wide_into(&sn.artist, &mut a);
            wide_into(&sn.app, &mut src);
            if !wstr_eq(&t, &m.title) || !wstr_eq(&a, &m.artist) || !wstr_eq(&src, &m.src) {
                m.title = t;
                m.artist = a;
                m.src = src;
                meta = true;
            }
            if m.status != sn.status || !m.has {
                m.status = sn.status;
                m.has = true;
                meta = true;
            }
            if m.tl_start != sn.tl_start || m.tl_end != sn.tl_end || m.tl_pos != sn.tl_pos || m.tl_upd != sn.tl_upd {
                m.tl_start = sn.tl_start;
                m.tl_end = sn.tl_end;
                m.tl_pos = sn.tl_pos;
                m.tl_upd = sn.tl_upd;
                tl = true;
            }
            m.can_prev = sn.can_prev;
            m.can_next = sn.can_next;
            m.can_seek = sn.can_seek;
        }
    }
    if sn.has && sn.art_seq != MEDIA.borrow().art_seq {
        ART_PX.set(s(64.0));
        let src = if sn.art_seq == 0 {
            None
        } else {
            media_worker::take_art(sn.art_seq).and_then(|b| decode_art_bytes(&b, ART_PX.get()))
        };
        {
            let mut m = MEDIA.borrow_mut();
            icon_free(&mut m.art);
            m.art.src = src;
            m.art_seq = sn.art_seq;
        }
        meta = true;
    }
    if meta {
        media_changed();
    } else if tl {
        notch_invalidate();
    }
}

/// The media changed: a new layout, and the notch.
pub fn media_changed() {
    relayout();
    notch_media();
}

/// At most 60 lines per session; command 1 is not logged.
pub(crate) fn media_log(cmd: i32, src: &str) {
    if cmd == 1 || S_LINES.get() >= 60 {
        return;
    }
    S_LINES.set(S_LINES.get() + 1);
    // GetLocalTime is unsafe in Rust; it only reads the clock.
    let t = unsafe { GetLocalTime() };
    let line = format!(
        "{:02}:{:02}:{:02}.{:03} media {} from {}{}",
        t.wHour,
        t.wMinute,
        t.wSecond,
        t.wMilliseconds,
        if cmd == 0 { "previous" } else { "next" },
        src,
        if S_LINES.get() == 60 {
            " (no more lines are logged)"
        } else {
            ""
        }
    );
    log(&line);
}

/// cmd: 0 previous, 1 play/pause, 2 next. Commands are queued for the GSMTC worker (media_worker.rs). Play/pause
/// flips on screen right away, so that the button feels quick; the real state follows with PlaybackInfoChanged.
pub fn media_cmd(cmd: i32, src: &str) {
    media_log(cmd, src);
    if !MEDIA.borrow().has {
        return;
    }
    let c = match cmd {
        0 => media_worker::Cmd::Prev,
        1 => media_worker::Cmd::Toggle,
        _ => media_worker::Cmd::Next,
    };
    media_worker::send(c);
    if cmd == 1 {
        let flipped = {
            let mut m = MEDIA.borrow_mut();
            match m.status {
                4 => {
                    m.status = 5;
                    true
                }
                5 => {
                    m.status = 4;
                    true
                }
                _ => false,
            }
        };
        if flipped {
            media_changed();
        }
    }
}

/// Seeks to `frac` (0..1) of the active session's timeline (done by the GSMTC worker).
pub fn media_seek(frac: f32) {
    if !MEDIA.borrow().has {
        return;
    }
    media_worker::send(media_worker::Cmd::Seek(frac));
}

// ---- widgets and dock size ----

/// Widget slot index (`0..MAX_WIDGET_SLOTS`) for pill `pi`, or `-1` if not a desktop widget.
pub fn wg_idx(pi: i32) -> i32 {
    super::widgets::wg_slot_idx(pi)
}

/// Scale factor for widget pill `pi` (`1.0` for non-widgets).
pub fn wg_scale(pi: i32) -> f32 {
    let k = wg_idx(pi);
    if k < 0 {
        1.0
    } else {
        WG_SCALE.get().get(k as usize).copied().unwrap_or(1.0)
    }
}

/// Height of the bar.
/// The dock look: one floating capsule with the apps (Dock, and the lower part of "Top bar and dock").
pub fn dock_look() -> bool {
    matches!(MODE.get(), MODE_DOCK | super::state::MODE_SPLIT)
}

/// Are Start and the tray at the top of the screen? Panels then open downward.
pub fn bar_on_top() -> bool {
    super::state::BAR_TOP.get() && bar_side() == 0 && MODE.get() != super::state::MODE_SPLIT || MODE.get() == super::state::MODE_SPLIT
}

/// Does the taskbar stand at the left (1) or right (2) side of the screen? 0 = it lies at the top or bottom.
/// "Top bar and dock" always lies.
pub fn bar_side() -> i32 {
    if MODE.get() == super::state::MODE_SPLIT { 0 } else { super::state::BAR_SIDE.get() }
}

/// The edge of the screen this part of the taskbar is at: 0 bottom, 1 top, 2 left, 3 right. -1 = it is no taskbar.
pub fn edge_of(pi: i32) -> i32 {
    match pi {
        super::state::P_SECOND => second_edge().unwrap_or(1),
        2 if MODE.get() == super::state::MODE_SPLIT => 1,
        0..NBOTTOM if bar_side() != 0 => bar_side() + 1,
        0..NBOTTOM => (bar_on_top() && MODE.get() != super::state::MODE_SPLIT) as i32,
        _ => -1,
    }
}

/// Set while a button of the taskbar is clicked: the edge its panel opens from.
pub static OPEN_FROM: SyncCell<Cell<Option<i32>>> = SyncCell::new(Cell::new(None));

/// Does this part stand at the left (1) or right (2) side?
pub fn side_of(pi: i32) -> i32 {
    (edge_of(pi) - 1).max(0)
}

/// The edge from which panels open that no button asked for.
pub fn main_edge() -> i32 {
    if bar_side() != 0 { bar_side() + 1 } else { bar_on_top() as i32 }
}

/// The edge of the second taskbar, when there is one. It is there while something is on it, and while it is arranged.
pub fn second_edge() -> Option<i32> {
    let split = [0, 1];
    let main = [main_edge()];
    let edge = crate::bar_plan::second_edge(super::state::BAR2.get(), if MODE.get() == super::state::MODE_SPLIT { &split } else { &main })?;
    let used = super::widgets::wg_is_edit_mode() || {
        let order = super::state::BAR_ORDER.borrow();
        order.iter().skip_while(|p| **p != Part::Second).any(|p| *p != Part::Second && !p.spacer() && bar_on(*p))
    };
    used.then_some(edge)
}

fn second_h() -> i32 {
    s((40.0 * bar_scale()).max(36.0))
}

/// Items are placed along the taskbar: that is x when it lies and y when it stands. This picks the right one for part
/// `pi`; widgets on the desktop always use x.
pub fn along(pi: i32, x: i32, y: i32) -> i32 {
    if side_of(pi) != 0 { y } else { x }
}

/// An item of the taskbar on the screen.
pub fn item_rect(it: &Item, p: &Pill) -> RECT {
    let (a, b) = (it.x as i32, (it.x + it.w) as i32);
    if side_of(it.pill) != 0 {
        RECT { left: p.x, top: p.y + a, right: p.x + p.w, bottom: p.y + b }
    } else {
        RECT { left: p.x + a, top: p.y, right: p.x + b, bottom: p.y + p.ht }
    }
}

/// Where a panel or menu of this item opens: the middle of its edge that faces the desktop. For a taskbar at the top it
/// is the upper edge; the panels know that.
pub fn item_anchor(it: &Item, p: &Pill) -> (i32, i32) {
    let r = item_rect(it, p);
    match side_of(it.pill) {
        1 => (r.right, (r.top + r.bottom) / 2),
        2 => (r.left, (r.top + r.bottom) / 2),
        _ => ((r.left + r.right) / 2, r.top),
    }
}

/// Screen space the first taskbar takes at each edge: bottom, top, left, right.
pub fn main_reserved() -> [i32; 4] {
    let floating = bar_h() + s(MARGIN_B as f32) + s(super::state::RESERVE_GAP as f32);
    if MODE.get() == super::state::MODE_SPLIT {
        return [floating, slim_h(), 0, 0];
    }
    let mut out = [0; 4];
    out[main_edge() as usize] = if MODE.get() == MODE_CLASSIC { bar_h() } else { floating };
    out
}

/// The same for all of the taskbar together.
pub fn all_reserved() -> [i32; 4] {
    let mut out = main_reserved();
    if let Some(e) = second_edge() {
        out[e as usize] += second_h() + s(MARGIN_B as f32) + s(super::state::RESERVE_GAP as f32);
    }
    out
}

/// Screen space kept free at the sides: (at the left, at the right).
pub fn reserved_sides() -> (i32, i32) {
    let r = all_reserved();
    (r[2], r[3])
}

/// Height of the slim upper bar of "Top bar and dock".
pub fn slim_h() -> i32 {
    s(if SMALL.get() { 32.0 } else { 38.0 } * (super::state::TOP_SIZE.get() as f32 / 100.0)).max(s(32.0))
}

/// Screen space kept free for the taskbar: (at the top, at the bottom).
pub fn reserved() -> (i32, i32) {
    let r = all_reserved();
    (r[1], r[0])
}

pub fn bar_h() -> i32 {
    let v: i32 = if SMALL.get() {
        BAR_H_SMALL
    } else if dock_look() {
        60
    } else if MODE.get() == MODE_SEGMENTED {
        BAR_H_SEG
    } else {
        BAR_H
    };
    s((v as f32 * bar_scale()).max(36.0))
}

/// Chosen thickness of the taskbar; 1 = as usual.
pub fn bar_scale() -> f32 {
    super::state::BAR_SIZE.get() as f32 / 100.0
}

pub fn slot_w() -> f32 {
    let v: i32 = if SMALL.get() {
        SLOT_SMALL
    } else if MODE.get() != MODE_CLASSIC {
        48
    } else {
        SLOT
    };
    sf(v as f32 * bar_scale())
}

pub fn tray_w() -> f32 {
    let v: i32 = if SMALL.get() {
        TRAY_SLOT_SMALL
    } else if dock_look() {
        36
    } else if MODE.get() == MODE_SEGMENTED {
        33
    } else {
        TRAY_SLOT
    };
    // The small pictures keep their size; they only get a little more or less room.
    sf(v as f32 * (1.0 + (bar_scale() - 1.0) * 0.4))
}

// ---- layout of dock and pills ----

/// Number of separators placed by `place_bottom`.
pub static NSEP: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

/// X of the dock's separators, within the dock pill.
pub static SEP_X: SyncCell<Cell<[f32; G_COUNT as usize]>> =
    SyncCell::new(Cell::new([0.0; G_COUNT as usize]));

/// Mixes two colors linearly by `t`.
pub fn mix_c(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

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
pub fn add_item(ty: i32, app: i32, group: i32, w: f32) {
    items_ensure();
    let n = NITEMS.get();
    if n >= MAXITEMS {
        return;
    }
    let w = if matches!(ty, super::state::IT_GAP | super::state::IT_LINE) { w } else { w + sf(super::state::BAR_SPACE.get() as f32) };
    // the mark matches the focus at once; a new layout doesn't start its animation from zero
    let act = if ty == IT_APP && app >= 0 && app < apps_count() && app_fg(app) { 1.0 } else { 0.0 };
    ITEMS.borrow_mut()[n as usize] = Item { ty, app, group, pill: -1, x: 0.0, w, hov: 0.0, dx: 0.0, act };
    NITEMS.set(n + 1);
}

/// Only one network icon, also with cable + Wi-Fi (see DrawNet).
pub fn net_slot_w() -> f32 {
    tray_w()
}

/// More apps than the screen has room for: they move closer together, down to half their width.
fn squeeze_apps(room: f32) {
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

/// Longest name shown next to an icon.
const LABEL_MAX: f32 = 132.0;

/// Name to show next to the icon of app `i`: only when names are on and the app is running.
pub fn app_label(i: i32) -> Option<String> {
    if !super::state::APP_LABELS.get() || bar_side() != 0 {
        return None;
    }
    APPS.borrow().get(i as usize).filter(|a| !a.wins.is_empty() && !a.name.is_empty()).map(|a| a.name.clone())
}

/// Width of an app on the taskbar: the icon, and its name when that is shown.
fn app_w(i: i32, slot: f32) -> f32 {
    app_label(i).map_or(slot, |n| {
        let _own = crate::lang::raw(); // names of programs are not translated
        (slot + measure_text(&n, TF_TRAY.borrow().as_ref()).min(sf(LABEL_MAX)) + sf(8.0)).ceil()
    })
}

/// The apps: pinned ones, then those that only run (a group of their own when that is chosen).
fn build_apps(slot: f32) {
    let split = match MODE.get() {
        MODE_SEGMENTED => super::core_c1::ini_int("shell", "segrun", 1) != 0,
        _ => dock_look() && super::core_c1::ini_int("shell", "dockrun", 1) != 0,
    };
    let napps = apps_count();
    for i in 0..napps {
        let (pin, nw) = app_pin_nw(i);
        if pin >= 0 || (nw > 0 && !split) {
            add_item(IT_APP, i, G_LEFT, app_w(i, slot));
        }
    }
    if split {
        for i in 0..napps {
            let (pin, nw) = app_pin_nw(i);
            if pin < 0 && nw > 0 {
                add_item(IT_APP, i, super::state::G_RUN, app_w(i, slot));
            }
        }
    }
}

/// Is this part of the taskbar switched on?
pub fn bar_on(p: Part) -> bool {
    match p {
        Part::Search => SEARCH.get(),
        Part::Clock => TRAY_CLOCK.get(),
        Part::Tasks => super::state::BAR_TASKVIEW.get(),
        Part::Stat => super::state::BAR_STAT.get(),
        Part::Weather => super::state::BAR_WEATHER.get(),
        Part::Title => MODE.get() == super::state::MODE_SPLIT && super::state::BAR_ON.get() & p.bit() != 0,
        _ => p.stays() || p.spacer() || super::state::BAR_ON.get() & p.bit() != 0,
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
    let one = tray_w().max(sf(26.0));
    Some((ty, match p {
        Part::Clock | Part::Battery | Part::Weather | Part::Timer | Part::Speed => sf(40.0),
        Part::Stat => sf(58.0),
        Part::Music | Part::Event => one,
        Part::Hidden => sf(26.0),
        _ => w,
    }))
}

fn bar_part_lying(p: Part) -> Option<(i32, f32)> {
    let slot = slot_w();
    let small = |t: &str| measure_text(t, TF_XS.borrow().as_ref());
    Some(match p {
        Part::Apps | Part::Second => return None,
        Part::Start => (IT_START, slot),
        Part::Search => (IT_SEARCH, slot),
        Part::Tasks => (IT_TASKVIEW, slot),
        Part::Gap => (super::state::IT_GAP, sf(18.0)),
        Part::Line => (super::state::IT_LINE, sf(13.0)),
        Part::Stat => (super::state::IT_STAT, small("100%") + small("RAM") + sf(24.0)),
        Part::Weather => (super::state::IT_WEATHER, tray_w() + measure_text("-38\u{B0}", TF_TRAY.borrow().as_ref()) + sf(8.0)),
        Part::Hidden => (IT_CHEV, sf(if SMALL.get() { 24.0 } else { 28.0 })),
        Part::Keyboard => {
            if !super::kbd::shown() {
                return None;
            }
            (super::state::IT_KBD, measure_text("WWW", TF_XS.borrow().as_ref()) + sf(12.0))
        }
        Part::Net => (IT_NET, net_slot_w()),
        Part::Sound => (IT_VOL, tray_w()),
        Part::Battery => {
            if !HAS_BAT.get() {
                return None;
            }
            let w = match super::state::BAT_STYLE.get() {
                1 => sf(38.0), // Number inside capsule
                2 => tray_w(), // Icon only
                _ => tray_w() + measure_text("100%", TF_TRAY.borrow().as_ref()) + sf(6.0), // Classic + %
            };
            (IT_BAT, w)
        }
        Part::Usb => {
            if USB_COUNT.get() <= 0 {
                return None;
            }
            (IT_USB, tray_w())
        }
        Part::Printer => {
            if !super::printer_tray::should_show_icon() {
                return None;
            }
            (super::state::IT_PRINTER, tray_w() + sf(4.0))
        }
        Part::Bell => (IT_BELL, tray_w() + sf(2.0)),
        Part::Clock => {
            // Two lines: "21.41 WIB" / "Thu, 5 Nov"
            let tw = measure_text(TIME_TZ.borrow().as_str(), TF_SS.borrow().as_ref());
            let dw = measure_text(DATE_SHORT.borrow().as_str(), TF_XS.borrow().as_ref());
            (IT_TCLOCK, tw.max(dw) + sf(20.0))
        }
        Part::Bin => (super::state::IT_BIN, tray_w() + sf(2.0)),
        Part::Desktop => (super::state::IT_DESKTOP, tray_w()),
        Part::Title => (super::state::IT_TITLE, super::widgets::bar_app_w()),
        Part::Music | Part::Event | Part::Timer | Part::Speed => return super::widgets::bar_live_part(p),
    })
}

/// Day and time on one line, as the upper bar of "Top bar and dock" shows them.
pub fn slim_clock() -> String {
    format!("{}   {}", DATE_SHORT.borrow(), TIME_TZ.borrow())
}
fn slim_clock_w() -> f32 {
    let _own = crate::lang::raw();
    measure_text(&slim_clock(), TF_SS.borrow().as_ref()) + sf(20.0)
}

/// The items of the taskbar, in the chosen order: parts before the apps form the left group, the others stand next to
/// the tray.
pub fn build_bottom() {
    let order = super::state::BAR_ORDER.borrow().clone();
    let order = if order.is_empty() { crate::bar_plan::default_order() } else { order };
    let mut group = G_NOTE;
    for (n, p) in order.into_iter().enumerate() {
        if p == Part::Apps {
            build_apps(slot_w());
            group = G_TRAY;
        } else if p == Part::Second {
            // Switched off, its things stand next to the tray instead of getting lost.
            if second_edge().is_some() {
                group = super::state::G_SECOND;
            }
        } else if bar_on(p) {
            let stands = if group == super::state::G_SECOND { side_of(super::state::P_SECOND) } else { bar_side() } != 0;
            if let Some((ty, mut w)) = bar_part(p, stands) {
                if group == G_TRAY && p == Part::Clock && MODE.get() == super::state::MODE_SPLIT {
                    w = slim_clock_w();
                }
                let group = if p == Part::Title { super::state::G_TITLE } else { group };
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
            let h = super::core_c4::create_pill(i);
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

/// Chosen length of a floating taskbar in pixels (0 = as long as what is on it).
fn wanted_len(sw: i32) -> i32 {
    (sw * super::state::BAR_LEN.get() / 100).min(sw - 2 * s(MARGIN_B as f32))
}

/// Left edge of a floating taskbar of width `w`: in the middle, or at the chosen side.
fn side_x(mx: i32, sw: i32, w: i32) -> i32 {
    let m = s(MARGIN_B as f32);
    let x = match super::state::BAR_ALIGN.get() {
        1 => mx + m,
        2 => mx + sw - m - w,
        _ => mx + (sw - w) / 2,
    };
    x.max(mx + m)
}

/// The dock's separator comes before the Left and Tray groups.
fn dock_sep_before(g: i32) -> bool {
    g == G_TRAY || g == G_LEFT || g == super::state::G_RUN
}

/// Places the items of group `g` in pill `pill`, one after the other from `start`. Gives the final X.
fn place_group(g: i32, pill: i32, start: f32) -> f32 {
    let n = NITEMS.get().max(0) as usize;
    let mut items = ITEMS.borrow_mut();
    let mut ix = start;
    for it in items.iter_mut().take(n) {
        if it.group == g {
            it.pill = pill;
            it.x = ix;
            ix += it.w;
        }
    }
    ix
}

/// Works out the pills and item positions of the taskbar: Classic (one full bar), Segmented (one pill per group), or
/// Dock (one capsule with separators). Fills `NSEP` and `SEP_X`.
pub fn place_bottom() {
    let mon = super::monitors::target_monitor().monitor;
    let side = bar_side();
    if side == 0 {
        place_bar(mon, bar_on_top());
        place_second(mon);
        return;
    }
    // Standing is lying on a screen that is turned: the left side is its top.
    place_bar(RECT { left: mon.top, top: mon.left, right: mon.bottom, bottom: mon.right }, side == 1);
    for p in PILLS.borrow_mut().iter_mut().take(NBOTTOM as usize).filter(|p| p.want) {
        (p.x, p.y, p.w, p.ht) = (p.y, p.x, p.ht, p.w);
    }
    place_second(mon);
}

/// The second taskbar: a capsule in the middle of its edge, as long as what is on it.
fn place_second(mon: RECT) {
    let Some(edge) = second_edge() else { return };
    let pad = sf(8.0);
    let end = place_group(super::state::G_SECOND, super::state::P_SECOND, pad);
    let (h, m) = (second_h(), s(MARGIN_B as f32));
    let room = if edge >= 2 { mon.bottom - mon.top } else { mon.right - mon.left } - 2 * m;
    let mut end = end;
    if end + pad > room as f32 {
        // A smaller screen or a long title: what is at the end stays away until there is room again.
        end = pad;
        let n = NITEMS.get().max(0) as usize;
        for it in ITEMS.borrow_mut().iter_mut().take(n).filter(|i| i.group == super::state::G_SECOND) {
            if it.x + it.w + pad > room as f32 {
                it.pill = -1;
            } else {
                end = it.x + it.w;
            }
        }
    }
    // Empty it is only seen while it is arranged, and then there has to be something to drop things on.
    let len = if end > pad { (end + pad).ceil() as i32 } else { s(170.0) }.min(room);
    let mut pills = PILLS.borrow_mut();
    let p = &mut pills[super::state::P_SECOND as usize];
    (p.w, p.ht) = if edge >= 2 { (h, len) } else { (len, h) };
    p.x = match edge {
        2 => mon.left + m,
        3 => mon.right - m - h,
        _ => mon.left + (mon.right - mon.left - len) / 2,
    };
    p.y = match edge {
        0 => mon.bottom - m - h,
        1 => mon.top + m,
        _ => mon.top + (mon.bottom - mon.top - len) / 2,
    };
    p.want = true;
}

/// Places a taskbar that lies at the bottom or, with `up`, at the top of `mon`.
fn place_bar(mon: RECT, up: bool) {
    items_ensure();
    pills_ensure();
    {
        let mut pills = PILLS.borrow_mut();
        for p in pills.iter_mut().take(NBOTTOM as usize) {
            p.want = false;
        }
    }
    NSEP.set(0);
    let mx = mon.left;
    let sw = (mon.right - mon.left).max(320);
    let my_bot = mon.bottom;
    let mode = MODE.get();
    let h = bar_h();
    let split = mode == super::state::MODE_SPLIT;
    let margin = s(if dock_look() { 12.0 } else { MARGIN_B as f32 });
    let y = if up && !split { mon.top + margin } else { my_bot - margin - h };
    let pad = sf(if dock_look() { 10.0 } else { PILL_PAD as f32 });
    let gap = sf(GAP as f32);
    let gc = G_COUNT as usize;
    // Lines, edges, and gaps between the groups take a little more.
    // In "Top bar and dock" what stands after the apps is on the upper bar and takes nothing from them.
    let above: f32 = ITEMS.borrow().iter().take(NITEMS.get().max(0) as usize).filter(|i| split && i.group == G_TRAY).map(|i| i.w).sum();
    squeeze_apps(sw as f32 - 2.0 * margin as f32 - sf(86.0) + above);
    let mut gw = [0.0f32; G_COUNT as usize];
    let mut has = [false; G_COUNT as usize];
    {
        let nitems = NITEMS.get().max(0) as usize;
        let items = ITEMS.borrow();
        for it in items.iter().take(nitems) {
            if it.group >= 0 && (it.group as usize) < gc {
                gw[it.group as usize] += it.w;
                has[it.group as usize] = true;
            }
        }
    }
    let ng = has.iter().filter(|&&b| b).count();
    if ng == 0 {
        return;
    }
    if mode == MODE_CLASSIC {
        // full bar at the edge: groups in the middle, tray on the right
        {
            let mut pills = PILLS.borrow_mut();
            let p0 = &mut pills[0];
            p0.x = mx;
            p0.y = if up { mon.top } else { my_bot - h };
            p0.w = sw;
            p0.ht = h;
            p0.want = true;
        }
        let gapc = sf(8.0);
        let mut block = 0.0f32;
        let mut nb = 0usize;
        for g in 0..G_TRAY as usize {
            if has[g] {
                block += gw[g];
                nb += 1;
            }
        }
        if nb > 1 {
            block += gapc * (nb - 1) as f32;
        }
        // In the middle, unless the tray needs that place.
        let free = sw as f32 - pad - gw[G_TRAY as usize] - gapc - block;
        let mut ix = if super::state::ICONS_LEFT.get() { pad } else { ((sw as f32 - block) / 2.0).floor().min(free).max(pad) };
        let mut k = 0usize;
        for g in 0..G_TRAY as usize {
            if !has[g] {
                continue;
            }
            if k > 0 {
                ix += gapc;
            }
            k += 1;
            ix = place_group(g as i32, 0, ix);
        }
        let tx = sw as f32 - pad - gw[G_TRAY as usize];
        place_group(G_TRAY, 0, tx);
        return;
    }
    if mode == MODE_SEGMENTED {
        // Centered 3-Island Floating Segmented Dock:
        // Island 0 (Start · Search · Task View) + 8 DIP gap + Island 1 (Pinned | Running Apps) + 8 DIP gap + Island 2 (Tray & Clock),
        // grouped tightly and centered horizontally as a cohesive dock.
        let seg_pad = sf(10.0);
        let sepw = sf(15.0);
        let seg_gap = sf(super::state::SEG_SPACE.get() as f32).round() as i32;

        let left_w = if has[G_NOTE as usize] { (gw[G_NOTE as usize] + 2.0 * seg_pad).ceil() as i32 } else { 0 };
        let tray_w = if has[G_TRAY as usize] { (gw[G_TRAY as usize] + 2.0 * seg_pad).ceil() as i32 } else { 0 };

        let has_pinned = has[G_LEFT as usize];
        let has_run = has[super::state::G_RUN as usize];
        let mut center_inner = 0.0f32;
        if has_pinned {
            center_inner += gw[G_LEFT as usize];
        }
        if has_pinned && has_run {
            center_inner += sepw;
        }
        if has_run {
            center_inner += gw[super::state::G_RUN as usize];
        }
        let center_w = if center_inner > 0.0 { (center_inner + 2.0 * seg_pad).ceil() as i32 } else { 0 };

        let count = (left_w > 0) as i32 + (center_w > 0) as i32 + (tray_w > 0) as i32;
        let mut total_w = left_w + center_w + tray_w + seg_gap * (count - 1).max(0);
        // A longer taskbar puts the islands further apart.
        let mut seg_gap = seg_gap;
        if count > 1 {
            let more = (wanted_len(sw) - total_w).max(0) / (count - 1);
            seg_gap += more;
            total_w += more * (count - 1);
        }
        let mut cur_x = side_x(mx, sw, total_w);

        if left_w > 0 {
            {
                let mut pills = PILLS.borrow_mut();
                let pl = &mut pills[0];
                pl.x = cur_x;
                pl.y = y;
                pl.w = left_w;
                pl.ht = h;
                pl.want = true;
            }
            place_group(G_NOTE, 0, seg_pad);
            cur_x += left_w + seg_gap;
        }

        let mut sep_x = SEP_X.get();
        let mut nsep = 0usize;
        if center_w > 0 {
            {
                let mut pills = PILLS.borrow_mut();
                let pl = &mut pills[1];
                pl.x = cur_x;
                pl.y = y;
                pl.w = center_w;
                pl.ht = h;
                pl.want = true;
            }
            let mut ix = seg_pad;
            if has_pinned {
                ix = place_group(G_LEFT, 1, ix);
            }
            if has_pinned && has_run {
                sep_x[0] = ix + sepw * 0.5;
                nsep = 1;
                ix += sepw;
            }
            if has_run {
                let _ = place_group(super::state::G_RUN, 1, ix);
            }
            cur_x += center_w + seg_gap;
        }
        SEP_X.set(sep_x);
        NSEP.set(nsep as i32);

        if tray_w > 0 {
            {
                let mut pills = PILLS.borrow_mut();
                let pl = &mut pills[2];
                pl.x = cur_x;
                pl.y = y;
                pl.w = tray_w;
                pl.ht = h;
                pl.want = true;
            }
            place_group(G_TRAY, 2, seg_pad);
        }
        return;
    }
    if split {
        // The slim bar: the app in front on the left, the tray and the clock on the right. Start, search, and task view
        // stay with the apps in the dock.
        {
            let mut pills = PILLS.borrow_mut();
            let p = &mut pills[2];
            (p.x, p.y, p.w, p.ht, p.want) = (mx, mon.top, sw, slim_h(), true);
        }
        place_group(super::state::G_TITLE, 2, sf(8.0));
        place_group(G_TRAY, 2, sw as f32 - sf(8.0) - gw[G_TRAY as usize]);
        has[G_TRAY as usize] = false; // it is placed
        if !has.contains(&true) {
            return;
        }
    }
    // Dock: one capsule; separators after the system buttons and before the tray
    let sepw = sf(17.0);
    let gapg = sf(2.0);
    let mut total = 2.0 * pad;
    let mut kk = 0usize;
    for g in 0..gc {
        if has[g] {
            total += gw[g];
            if kk > 0 {
                total += if dock_sep_before(g as i32) { sepw } else { gapg };
            }
            kk += 1;
        }
    }
    // A longer taskbar: the outer groups go to its ends and the apps stay between them.
    let long = (total.ceil() as i32).max(wanted_len(sw));
    let spare = ((long as f32 - total.ceil()) / 2.0).floor().max(0.0);
    let pw = long;
    {
        let mut pills = PILLS.borrow_mut();
        let p0 = &mut pills[0];
        p0.w = pw;
        p0.ht = h;
        p0.x = side_x(mx, sw, pw);
        p0.y = y;
        p0.want = true;
    }
    let mut ix = pad;
    let mut k = 0usize;
    let mut spread = false;
    let mut sep_x = SEP_X.get();
    let mut nsep = 0usize;
    for g in 0..gc {
        if !has[g] {
            continue;
        }
        let tray = g == G_TRAY as usize;
        // The apps begin with half of the free room, and the tray stands at the end.
        let apps_start = g != G_NOTE as usize && !tray && !spread;
        if k > 0 {
            if dock_sep_before(g as i32) {
                // The line stays with the group at the end it belongs to.
                let at = if tray { pw as f32 - pad - gw[g] - sepw } else { ix };
                if nsep < gc {
                    sep_x[nsep] = at + sepw / 2.0;
                    nsep += 1;
                }
                ix = at + sepw;
            } else {
                ix += gapg;
            }
        } else if tray {
            ix = pw as f32 - pad - gw[g];
        }
        if apps_start {
            ix += spare;
            spread = true;
        }
        k += 1;
        ix = place_group(g as i32, 0, ix);
    }
    SEP_X.set(sep_x);
    NSEP.set(nsep as i32);
}

/// The clock at the top left and media at the top right, then `widgets_place`. The loop also touches `IT_USB` (16 >
/// `IT_MEDIA_MAIN`).
pub fn place_top() {
    items_ensure();
    pills_ensure();
    let mon = super::monitors::target_monitor().monitor;
    let mx = mon.left;
    let my = mon.top + reserved().0;
    let sw = (mon.right - mon.left).max(640);
    let sh = (mon.bottom - mon.top).max(480);
    let m = s(22.0);
    {
        let mut pills = PILLS.borrow_mut();
        pills[P_CLOCK as usize].want = false;
        pills[P_MEDIA as usize].want = false;
    }
    let mut x = 0.0f32;
    let n = NITEMS.get().max(0) as usize;
    {
        let mut items = ITEMS.borrow_mut();
        for it in items.iter_mut().take(n) {
            if it.ty == IT_CLOCK {
                let tz_s = TZ.borrow();
                let tz_w = if tz_s.is_empty() {
                    0.0
                } else {
                    sf(7.0) + measure_text(tz_s.as_str(), TF_TZ.borrow().as_ref())
                };
                let tw = measure_text(TIME.borrow().as_str(), TF_HUGE.borrow().as_ref()) + tz_w;
                let dw = measure_text(DATE.borrow().as_str(), TF_B.borrow().as_ref());
                let pw = (sf(22.0) + tw.max(dw) + sf(26.0)).ceil() as i32;
                let mut pills = PILLS.borrow_mut();
                let p = &mut pills[P_CLOCK as usize];
                p.w = pw;
                p.ht = s(86.0);
                p.x = mx + m;
                p.y = my + m;
                p.want = true;
                it.pill = P_CLOCK;
                it.x = 0.0;
                it.w = pw as f32;
            } else if it.ty == IT_MEDIA_MAIN {
                let mut pills = PILLS.borrow_mut();
                let p = &mut pills[P_MEDIA as usize];
                p.w = s(392.0);
                p.ht = s(84.0);
                p.x = sw - m - p.w;
                p.y = my + m;
                p.want = true;
                let ctl = sf(34.0) + sf(42.0) + sf(34.0) + sf(12.0);
                it.pill = P_MEDIA;
                it.x = 0.0;
                it.w = p.w as f32 - ctl;
                x = it.w;
            } else if it.ty > IT_MEDIA_MAIN && it.group < 0 {
                // Only the media buttons; items of the tray also have higher numbers.
                it.pill = P_MEDIA;
                it.x = x;
                x += it.w;
            }
        }
    }
    widgets_place(sw, sh);
}

/// The top pills only appear while the desktop is active. `PEEK` (--peek) always shows them.
pub fn top_blocked() -> bool {
    if PEEK.get() {
        return false;
    }
    FG_VALID.get() || POP_OPEN.get() || FLY_OPEN.get() || QUIET.get() || PANEL_OPEN.get() >= 0
}

/// The top pills (index >= `P_TOP`) follow the desktop layer when `DESK_LAYER` is on.
pub fn desk_layer(i: i32) -> bool {
    DESK_LAYER.get() && i >= P_TOP
}

/// Is `h` the window of a top pill (`P_TOP..MAXPILLS`)?
pub fn is_top_pill_wnd(h: HWND) -> bool {
    if h.0.is_null() {
        return false;
    }
    let pills = PILLS.borrow();
    (P_TOP..MAXPILLS).any(|i| pills.get(i as usize).map_or(false, |p| p.h.0 == h.0))
}

/// Return the visible desktop widget pill (`P_TOP..MAXPILLS`) deepest in Z-order (closest to desktop).
pub fn lowest_visible_widget_pill() -> Option<HWND> {
    let handles: Vec<HWND> = {
        let pills = PILLS.borrow();
        (P_TOP..MAXPILLS)
            .filter_map(|i| pills.get(i as usize).map(|p| p.h))
            .filter(|h| !h.0.is_null() && unsafe { IsWindowVisible(*h) }.as_bool())
            .collect()
    };
    if handles.is_empty() {
        return None;
    }
    let mut last: Option<HWND> = None;
    let mut cur = unsafe { GetTopWindow(None) }.unwrap_or_default();
    let mut guard = 0;
    while !cur.0.is_null() && guard < 512 {
        if handles.contains(&cur) {
            last = Some(cur);
        }
        cur = unsafe { GetWindow(cur, GW_HWNDNEXT) }.unwrap_or_default();
        guard += 1;
    }
    last.or_else(|| handles.last().copied())
}

/// Puts the top pills right below the lowest real program window (or on top of the normal band while on the desktop),
/// and always ABOVE the desktop and the live wallpaper.
pub fn pills_to_desk(desk: Option<HWND>) {
    if !DESK_LAYER.get() {
        return;
    }
    // Copy the handles and release PILLS: SetWindowPos can send messages to our wndproc, which uses PILLS too.
    let handles: Vec<HWND> = {
        let pills = PILLS.borrow();
        (P_TOP..MAXPILLS)
            .filter_map(|i| pills.get(i as usize).map(|p| p.h))
            .filter(|h| !h.0.is_null())
            .collect()
    };
    if handles.is_empty() {
        return; // not made yet: the mark stays for the next call
    }
    DESK_Z_DIRTY.set(false);
    let desk_h: HWND = match desk {
        Some(d) if !d.0.is_null() => d,
        // Our own desktop first: while the UWP host runs, Explorer's "Progman" sits below it.
        _ if !DESK.get().0.is_null() => DESK.get(),
        _ => unsafe { FindWindowW(w!("Progman"), PCWSTR::null()) }.unwrap_or_default(),
    };
    let shell_h = unsafe { windows::Win32::UI::WindowsAndMessaging::GetShellWindow() };
    let me = std::process::id();

    // Top-down scan across non-topmost windows: find the lowest visible, non-minimized, non-cloaked real
    // application window. This is immune to hidden windows, WorkerW reordering, or Wallpaper Engine raising its layer.
    let mut lowest_app = HWND::default();
    let mut cur = unsafe { GetTopWindow(None) }.unwrap_or_default();
    let mut guard = 0;
    while !cur.0.is_null() && guard < 512 {
        guard += 1;
        let next = unsafe { GetWindow(cur, GW_HWNDNEXT) }.unwrap_or_default();
        let ex = unsafe { GetWindowLongPtrW(cur, GWL_EXSTYLE) } as u32;
        if (ex & WS_EX_TOPMOST.0) != 0 {
            cur = next;
            continue;
        }
        if cur == desk_h
            || cur == DESK.get()
            || cur == shell_h
            || is_top_pill_wnd(cur)
            || super::wallapps::is_wallapps_layer(cur)
        {
            cur = next;
            continue;
        }
        if !unsafe { IsWindowVisible(cur) }.as_bool() || unsafe { IsIconic(cur) }.as_bool() {
            cur = next;
            continue;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(cur, Some(&mut pid)) };
        if pid == me {
            cur = next;
            continue;
        }
        let mut rc = RECT::default();
        if unsafe { GetWindowRect(cur, &mut rc) }.is_err() || rc.right <= rc.left || rc.bottom <= rc.top {
            cur = next;
            continue;
        }
        let mut cloaked: u32 = 0;
        let _ = unsafe {
            windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
                cur,
                windows::Win32::Graphics::Dwm::DWMWA_CLOAKED,
                &mut cloaked as *mut u32 as *mut std::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            )
        };
        if cloaked != 0 {
            cur = next;
            continue;
        }
        if (ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0))
            == (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0)
        {
            cur = next;
            continue;
        }
        let mut cls = [0u16; 32];
        let n = unsafe { GetClassNameW(cur, &mut cls) }.clamp(0, cls.len() as i32) as usize;
        let cls_s = String::from_utf16_lossy(&cls[..n]);
        if matches!(cls_s.as_str(), "WorkerW" | "Progman" | "AetherRSDesktop") {
            cur = next;
            continue;
        }
        if super::wallapps::is_wallpaper_app_window(cur) {
            let st = unsafe { GetWindowLongPtrW(cur, GWL_STYLE) } as u32;
            if (st & WS_CAPTION.0) == 0 {
                cur = next;
                continue;
            }
        }
        lowest_app = cur;
        cur = next;
    }

    let after = if lowest_app.0.is_null() { HWND_TOP } else { lowest_app };
    let fl = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    let mut prev = after;
    for h in &handles {
        let _ = unsafe { SetWindowPos(*h, Some(prev), 0, 0, 0, 0, fl) };
        prev = *h;
    }
    if super::wallapps::wallapps_active() {
        // Keep `live` strictly below the lowest widget pill and Wallpaper Engine strictly below `live`.
        super::wallapps::wallapps_place_below(prev);
    }
}

/// Index of the pressed item; `-1` when there is none.
pub static PRESSED: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

/// Set when the programs or items changed and `relayout` is needed.
pub static LAYOUT_DIRTY: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// The number of programs, always from `APPS.len()`.
pub fn apps_count() -> i32 {
    APPS.borrow().len() as i32
}

/// Are two rectangles the same?
pub fn rect_eq(a: &RECT, b: &RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}


/// Shows or hides a pill and sets its position.
pub fn apply_pills(repaint: bool) {
    if QUITTING.get() {
        return;
    }
    pills_ensure();
    if DESK_Z_DIRTY.get() {
        pills_to_desk(None); // before the first pill appears
    }
    super::personal::on_fullscreen(FULLSCREEN.get());
    super::quiet::look();
    super::barhide::think();
    let mut repaint = repaint;
    for i in 0..MAXPILLS {
        let iu = i as usize;
        // A copy, so that `PILLS` isn't borrowed while Win32 is called.
        let p = PILLS.borrow()[iu];
        if p.h.0.is_null() {
            continue;
        }
        let mut vis = w12_should_show_pill(
            p.want,
            FULLSCREEN.get(),
            FULLSCREEN_START_PEEK.get(),
            i < NBOTTOM,
        );
        vis = vis && !super::barhide::gone(i);
        if vis && i >= P_TOP && !DESK_LAYER.get() {
            vis = !top_blocked();
        }
        if vis {
            let (dx, dy) = super::barhide::shift(i, &p);
            let r = RECT { left: p.x + dx, top: p.y + dy, right: p.x + dx + p.w, bottom: p.y + dy + p.ht };
            if !p.shown || !rect_eq(&r, &p.applied) {
                // Only goes to the top of the topmost band when it first appears. Later changes use SWP_NOZORDER, so
                // that the pill doesn't jump over an open Quick Settings or flyout. The order of desktop layer pills
                // is never changed here (`pills_to_desk` does that).
                let mut fl = SWP_NOACTIVATE | SWP_SHOWWINDOW;
                if p.topped || desk_layer(i) {
                    fl = fl | SWP_NOZORDER;
                }
                let _ = unsafe { SetWindowPos(p.h, Some(HWND_TOPMOST), r.left, r.top, p.w, p.ht, fl) };
                {
                    let mut pills = PILLS.borrow_mut();
                    pills[iu].topped = true;
                    pills[iu].applied = r;
                }
                repaint = true;
            }
            if repaint {
                w12_invalidate(p.h, None, false);
            }
        } else if p.shown {
            let _ = unsafe { ShowWindow(p.h, SW_HIDE) };
            // Reset `topped` and `applied` so the next time a theme or mode reveals this pill it is
            // cleanly placed back in its intended Z-order band instead of behind normal app windows.
            let mut pills = PILLS.borrow_mut();
            pills[iu].topped = false;
            pills[iu].applied = RECT::default();
        }
        PILLS.borrow_mut()[iu].shown = vis;
    }
    widgets_visibility();
    glow_update();
    notch_sync();
    super::mirror::arrange();
}

/// Draws the visible pills again.
pub fn invalidate_pills(bottom: bool, top: bool) {
    pills_ensure();
    for i in 0..MAXPILLS {
        let want = if i < NBOTTOM { bottom } else { i >= P_TOP && top };
        let p = PILLS.borrow()[i as usize];
        if want && !p.h.0.is_null() && p.shown {
            w12_invalidate(p.h, None, false);
        }
    }
}

/// Transparent `(side_pad_px, headroom_px)` reserved around a horizontal floating dock pill when
/// macOS Magnification (`BAR_ZOOM == 2`) is active, so the capsule expands smoothly left/right and
/// magnified icons rise cleanly above the dock edge without ever clipping or overlapping.
/// Because layered pixels with `alpha == 0` are natively click-through, this adds zero hit-test interference.
pub fn dock_mag_pad(pi: i32) -> (i32, i32) {
    if super::state::BAR_ZOOM.get() != 2 || SMALL.get() || pi < 0 || pi >= NBOTTOM || side_of(pi) != 0 {
        return (0, 0);
    }
    let eligible = (pi == 0 && dock_look()) || (pi == 1 && MODE.get() == MODE_SEGMENTED);
    if !eligible {
        return (0, 0);
    }
    (s(68.0), s(30.0))
}

fn apply_dock_mag_headroom() {
    let n = NITEMS.get().max(0) as usize;
    let on_top = bar_on_top();
    for pi in 0..NBOTTOM {
        let (side, head) = dock_mag_pad(pi);
        if side <= 0 && head <= 0 {
            continue;
        }
        {
            let mut pills = PILLS.borrow_mut();
            let p = &mut pills[pi as usize];
            if !p.want {
                continue;
            }
            p.x -= side;
            p.w += side * 2;
            if on_top {
                p.ht += head;
            } else {
                p.y -= head;
                p.ht += head;
            }
        }
        {
            let mut items = ITEMS.borrow_mut();
            for it in items.iter_mut().take(n) {
                if it.pill == pi {
                    it.x += side as f32;
                }
            }
        }
        if (pi == 0 && dock_look()) || (pi == 1 && MODE.get() == MODE_SEGMENTED) {
            let mut sep = SEP_X.get();
            for s_i in 0..NSEP.get().clamp(0, G_COUNT) as usize {
                sep[s_i] += side as f32;
            }
            SEP_X.set(sep);
        }
    }
}

/// Arranges items and pills again and puts them in place.
pub fn relayout() {
    if QUITTING.get() {
        return;
    }
    items_ensure();
    // Remember the hover states and the HOT item's type and program first, because NITEMS is reset.
    let hot = HOT.get();
    let n_old = NITEMS.get();
    let mut hot_type = -1;
    let mut hot_app = -1;
    let mut saved: Vec<(i32, i32, f32)> = Vec::new();
    {
        let items = ITEMS.borrow();
        if hot >= 0 && hot < n_old {
            hot_type = items[hot as usize].ty;
            hot_app = items[hot as usize].app;
        }
        for it in items.iter().take(n_old as usize) {
            if it.hov > 0.001 {
                saved.push((it.ty, it.app, it.hov));
            }
        }
    }
    NITEMS.set(0);
    build_bottom();
    build_top();
    place_bottom();
    apply_dock_mag_headroom();
    place_top();
    let n = NITEMS.get() as usize;
    {
        let mut items = ITEMS.borrow_mut();
        for it in items.iter_mut().take(n) {
            it.dx = it.x;
        }
    }
    DRAG_ON.set(false);
    DRAG_CAND.set(false);
    DRAG_ITEM.set(-1);
    HOT.set(-1);
    PRESSED.set(-1);
    {
        let mut items = ITEMS.borrow_mut();
        for i in 0..n {
            let it = &mut items[i];
            for &(t, a, h) in &saved {
                if it.ty == t && it.app == a {
                    it.hov = h;
                }
            }
            if it.ty == hot_type && it.app == hot_app {
                HOT.set(i as i32);
            }
        }
    }
    apply_pills(true);
}

/// `EnumWindows` callback: links task windows to programs. `lp` holds the foreground window.
unsafe extern "system" fn enum_win(h: HWND, lp: LPARAM) -> BOOL {
    if !is_task_window(h) {
        return BOOL(1);
    }
    if IsIconic(h).as_bool() {
        super::core_c3b::hide_minimized_stub(h);
    }
    let Some(w) = window_identity(h) else {
        return BOOL(1);
    };
    // APPS isn't borrowed while match/add run: both use it themselves.
    let i = match match_app(&w) {
        Some(i) => i,
        None => match add_running_app(&w, h) {
            Some(i) => {
                LAYOUT_DIRTY.set(true);
                i
            }
            None => return BOOL(1),
        },
    };
    let mut apps = APPS.borrow_mut();
    if let Some(a) = apps.get_mut(i) {
        if (a.wins.len() as i32) < MAXW {
            a.wins.push(h);
        }
        if h.0 as isize == lp.0 {
            a.fg = true;
        }
    }
    BOOL(1)
}

/// A fingerprint of the programs, to notice changes.
pub fn apps_signature() -> u32 {
    let apps = APPS.borrow();
    let mut h: u32 = 2166136261u32 ^ (apps.len() as u32);
    for a in apps.iter() {
        let bits = ((a.wins.len() as u32) << 2) | (a.fg as u32) | ((a.flash as u32) << 1);
        h = (h ^ bits).wrapping_mul(16777619u32);
    }
    h
}

/// Looks for task windows, rebuilds the programs and updates the screen.
pub fn refresh_windows() {
    let sig0 = apps_signature();
    {
        let mut wc = WC.borrow_mut();
        for e in wc.iter_mut() {
            e.seen = false;
        }
    }
    // Remember which ones were running and empty their window lists; `enum_win` fills them again.
    let was_running: Vec<bool> = {
        let mut apps = APPS.borrow_mut();
        let v: Vec<bool> = apps.iter().map(|a| !a.wins.is_empty()).collect();
        for a in apps.iter_mut() {
            a.wins.clear();
            a.fg = false;
        }
        v
    };
    let before = was_running.len();
    let fg = unsafe { GetForegroundWindow() };
    let _ = unsafe { EnumWindows(Some(enum_win), LPARAM(fg.0 as isize)) };
    {
        let apps = APPS.borrow();
        for i in 0..before.min(apps.len()) {
            if apps[i].pin < 0 && was_running[i] != !apps[i].wins.is_empty() {
                LAYOUT_DIRTY.set(true);
            }
        }
    }
    // Drop programs that aren't running, except pinned ones (pin >= 0 or spin != 0). The index stays when one is
    // removed.
    let mut i = 0usize;
    loop {
        if i >= APPS.borrow().len() {
            break;
        }
        let remove = {
            let mut apps = APPS.borrow_mut();
            let a = &mut apps[i];
            if a.fg || a.wins.is_empty() {
                a.flash = false;
            }
            a.pin < 0 && a.spin == 0 && a.wins.is_empty()
        };
        if remove {
            let mut gone = APPS.borrow_mut().remove(i);
            icon_free(&mut gone.icon);
            LAYOUT_DIRTY.set(true);
        } else {
            i += 1;
        }
    }
    WC.borrow_mut().retain(|e| e.seen);
    super::compat::buttons_sync();
    let sig_changed = apps_signature() != sig0;
    if LAYOUT_DIRTY.get() {
        LAYOUT_DIRTY.set(false);
        relayout();
    } else if sig_changed {
        invalidate_pills(true, false); // only draw when something changed
    }
    if sig_changed {
        start_lists_invalidate();
        start_anim(); // the active mark is animated too
        super::widgets::bar_app_tick();
    }
}


