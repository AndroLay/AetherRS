//! Windows that arrange themselves (`[windows] autotile`). Each screen is divided among its windows; when one comes, goes,
//! or is minimized, the others take the room.
//!
//! Every window keeps its turn, whichever one is in front, so nothing changes places by itself. Dragging a window onto
//! another swaps the two; dragging the edge between the large window and the others moves that edge. Left out are windows
//! with a fixed size, programs with a place of their own (window rules), and windows the user took out.

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint, MonitorFromWindow};
use aether_core::few::SortFew;
use aether_shell_rt::prefs::{ini_int, ini_string};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::FULLSCREEN;
use aether_shell_rt::win::{MSG, s};
use aether_shell_rt::window_identity::is_task_window;

const T_TILE: usize = 0x5902;
static AUTOTILE: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// More windows than this on one screen would be too small to use; the others stay where they are.
const MOST: usize = 12;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    Grid,
    /// One large window, the others beside it.
    Main,
    Columns,
}

impl Layout {
    pub fn named(s: &str) -> Self {
        match s {
            "main" => Self::Main,
            "columns" => Self::Columns,
            _ => Self::Grid,
        }
    }
}

/// The part of the screen for each of `n` windows (left, top, right, bottom). `part` = how much the large window gets,
/// `tall` = the screen is higher than wide, so they lie below each other instead of side by side.
pub fn cells(layout: Layout, n: usize, part: f32, tall: bool) -> Vec<[f32; 4]> {
    let part = part.clamp(0.2, 0.8);
    let side_by_side = |n: usize| (0..n).map(|i| [i as f32 / n as f32, 0.0, (i + 1) as f32 / n as f32, 1.0]).collect::<Vec<_>>();
    let turn = |v: Vec<[f32; 4]>| -> Vec<[f32; 4]> { v.into_iter().map(|c| [c[1], c[0], c[3], c[2]]).collect() };
    let out = match layout {
        Layout::Columns if n <= 4 => side_by_side(n),
        Layout::Main if n > 1 => {
            // Up to three others lie below each other; more of them make a grid.
            let others = if n <= 4 { turn(side_by_side(n - 1)) } else { super::place::grid_fracs(n - 1) };
            let room = 1.0 - part;
            std::iter::once([0.0, 0.0, part, 1.0]).chain(others.into_iter().map(|c| [part + c[0] * room, c[1], part + c[2] * room, c[3]])).collect()
        }
        _ => super::place::grid_fracs(n),
    };
    if tall { turn(out) } else { out }
}

/// The turns of the windows: those that are gone are forgotten, new ones come last. `front` = all windows, front to back.
/// The very first time the window in front comes first.
pub fn turns(before: &[isize], front: &[isize], alive: &dyn Fn(isize) -> bool) -> Vec<isize> {
    let mut out: Vec<isize> = before.iter().copied().filter(|w| alive(*w)).collect();
    let new = front.iter().copied().filter(|w| !before.contains(w));
    if out.is_empty() {
        out.extend(new);
    } else {
        // The newest is in front, and comes last.
        out.extend(new.collect::<Vec<_>>().into_iter().rev());
    }
    out
}

/// Where the edge of the large window is after a window was resized by hand; None = the edge was not moved.
/// `from` and `to` are the sides along the direction in which the screen is divided, `work` that of the screen.
pub fn moved_edge(large: bool, from: [i32; 2], to: [i32; 2], work: [i32; 2]) -> Option<f32> {
    let i = usize::from(large);
    let wide = work[1] - work[0];
    ((from[i] - to[i]).abs() > 8 && wide > 0).then(|| ((to[i] - work[0]) as f32 / wide as f32).clamp(0.2, 0.8))
}

static LAYOUT: SyncCell<Cell<Layout>> = SyncCell::new(Cell::new(Layout::Grid));
static GAP: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(3));
static PART: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.6));
static TURNS: SyncCell<RefCell<Vec<isize>>> = SyncCell::new(RefCell::new(Vec::new()));
/// Taken out by the user or by a window rule.
static OUT: SyncCell<RefCell<Vec<isize>>> = SyncCell::new(RefCell::new(Vec::new()));
/// Maximized by the user: they cover the others, and get their place back when they are restored.
static LARGE: SyncCell<RefCell<Vec<isize>>> = SyncCell::new(RefCell::new(Vec::new()));
/// The window being dragged and where it was.
static DRAG: SyncCell<Cell<Option<(isize, RECT)>>> = SyncCell::new(Cell::new(None));
/// Pre-tiled original window rects so disabling Auto Tiling cleanly restores user positions (`71-19`).
static SAVED_RECTS: SyncCell<RefCell<Vec<(isize, RECT)>>> = SyncCell::new(RefCell::new(Vec::new()));

thread_local! {
    /// Screens whose edges were moved by hand: the part of each window. It counts as long as the same windows are there.
    static OWN: RefCell<Vec<(isize, Vec<(isize, [f32; 4])>)>> = const { RefCell::new(Vec::new()) };
}

/// The windows arranged beside `h` and `h` itself; `None` = it isn't arranged.
pub(super) fn beside(h: HWND) -> Option<Vec<HWND>> {
    let id = h.0 as isize;
    let turns = TURNS.borrow().clone();
    if !AUTOTILE.get() || !turns.contains(&id) || !takes_part(h) {
        return None;
    }
    let m = screen_of(id);
    // SAFETY: a plain question.
    let there = |w: &HWND| screen_of(w.0 as isize) == m && takes_part(*w) && !unsafe { IsZoomed(*w) }.as_bool();
    Some(turns.into_iter().map(|w| HWND(w as *mut _)).filter(there).collect())
}

pub(super) fn gap() -> i32 {
    s(GAP.get() as f32)
}

/// Takes an arranged window out of the arrangement. `false` = it isn't arranged.
pub(super) fn left_alone(h: HWND) -> bool {
    let ours = beside(h).is_some();
    if ours {
        leave_out(h);
    }
    ours
}

/// The edges of arranged windows were moved: they keep these parts. `to` = where they are now, without frames.
/// `false` = they aren't arranged.
pub(super) fn reshaped(wins: &[HWND], to: &[[i32; 4]]) -> bool {
    let Some(work) = wins.first().filter(|w| beside(**w).is_some()).and_then(|w| super::place::work_of(*w)) else { return false };
    let g = gap();
    // The reverse of `tile_into`: a whole gap at the edges of the screen, half of one between windows.
    let part = |v: i32, from: i32, to: i32, inner: i32| {
        if v - from <= g + 2 {
            0.0
        } else if to - v <= g + 2 {
            1.0
        } else {
            (v + inner - from) as f32 / (to - from).max(1) as f32
        }
    };
    let area = |r: &[i32; 4]| {
        let (x, y) = ((work.left, work.right), (work.top, work.bottom));
        [part(r[0], x.0, x.1, -g / 2), part(r[1], y.0, y.1, -g / 2), part(r[2], x.0, x.1, g / 2), part(r[3], y.0, y.1, g / 2)]
    };
    let m = screen_of(wins[0].0 as isize);
    let parts = wins.iter().zip(to).map(|(w, r)| (w.0 as isize, area(r))).collect();
    OWN.with_borrow_mut(|o| {
        o.retain(|s| s.0 != m);
        o.push((m, parts));
    });
    true
}

/// The parts the user gave these windows. Other windows than then: forgotten.
fn own_parts(m: isize, mine: &[HWND]) -> Option<Vec<[f32; 4]>> {
    OWN.with_borrow_mut(|o| {
        let i = o.iter().position(|s| s.0 == m)?;
        let parts = &o[i].1;
        let part = |w: &HWND| parts.iter().find(|p| p.0 == w.0 as isize).map(|p| p.1);
        let all = mine.iter().map(part).collect::<Option<Vec<_>>>().filter(|v| v.len() == parts.len());
        if all.is_none() {
            o.remove(i);
        }
        all
    })
}

pub fn tiling_on() -> bool {
    AUTOTILE.get()
}

/// Windows came, went, or were moved: arrange them when it is quiet.
pub fn tile_soon() {
    tile_after(260);
}

pub fn tile_after(ms: u32) {
    if AUTOTILE.get() {
        // SAFETY: timer on our own message window; a second window within that time starts it again.
        unsafe { SetTimer(Some(MSG.get()), T_TILE, ms, Some(tile_tick)) };
    }
}

unsafe extern "system" fn tile_tick(_h: HWND, _m: u32, _id: usize, _t: u32) {
    let _ = KillTimer(Some(MSG.get()), T_TILE);
    if AUTOTILE.get() && !FULLSCREEN.get() {
        arrange();
    }
}

/// Read the settings again. Also the start.
pub fn reload() {
    let layout = Layout::named(&ini_string("windows", "tilelayout", "grid", 16));
    if LAYOUT.replace(layout) != layout {
        OWN.take();
    }
    GAP.set(ini_int("windows", "tilegap", 3).clamp(0, 40));
    let on = ini_int("windows", "autotile", 0) == 1;
    if AUTOTILE.replace(on) && !on {
        stop();
    }
    tile_soon();
}

/// Switched off: restore every still-alive window back to its pre-tiled position (`71-19`).
fn stop() {
    let saved: Vec<(isize, RECT)> = SAVED_RECTS.borrow_mut().drain(..).collect();
    for (id, r) in saved {
        let h = HWND(id as *mut _);
        // SAFETY: only reposition live, non-minimized, non-maximized windows back to their original rect.
        unsafe {
            if IsWindow(Some(h)).as_bool() && !IsIconic(h).as_bool() && !IsZoomed(h).as_bool() {
                let w = (r.right - r.left).max(160);
                let ht = (r.bottom - r.top).max(120);
                let _ = SetWindowPos(h, None, r.left, r.top, w, ht, SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
    }
    TURNS.borrow_mut().clear();
    OUT.borrow_mut().clear();
    LARGE.borrow_mut().clear();
    DRAG.set(None);
    OWN.take();
}

fn alive(w: isize) -> bool {
    // SAFETY: plain question.
    unsafe { IsWindow(Some(HWND(w as *mut _))) }.as_bool()
}

fn takes_part(h: HWND) -> bool {
    // SAFETY: plain questions about a window.
    unsafe {
        let style = GetWindowLongW(h, GWL_STYLE) as u32;
        // Dialogs and tools of a fixed size have no edge to drag or can't be maximized.
        let free = style & WS_THICKFRAME.0 != 0 && style & WS_MAXIMIZEBOX.0 != 0;
        free && is_task_window(h) && !IsIconic(h).as_bool() && !OUT.borrow().contains(&(h.0 as isize))
    }
}

/// The windows that take part, front to back.
fn windows_now() -> Vec<isize> {
    let mut out = Vec::new();
    // SAFETY: walks the windows; one that goes away meanwhile ends the walk.
    let mut h = unsafe { GetTopWindow(None) }.unwrap_or_default();
    for _ in 0..2000 {
        if h.0.is_null() {
            break;
        }
        if takes_part(h) {
            out.push(h.0 as isize);
        }
        // SAFETY: as above.
        h = unsafe { GetWindow(h, GW_HWNDNEXT) }.unwrap_or_default();
    }
    out
}

fn screen_of(w: isize) -> isize {
    // SAFETY: plain question.
    unsafe { MonitorFromWindow(HWND(w as *mut _), MONITOR_DEFAULTTONEAREST) }.0 as isize
}

/// Give every window its place.
pub fn arrange() {
    if DRAG.get().is_some_and(|d| alive(d.0)) {
        return;
    }
    DRAG.set(None);
    let known = TURNS.borrow().clone();
    let mut front = windows_now();
    front.retain(|w| {
        let h = HWND(*w as *mut _);
        let own = !known.contains(w) && super::rules::has_own_place(h);
        if own {
            leave_out(h);
        }
        !own
    });
    let all = turns(&known, &front, &alive);
    *TURNS.borrow_mut() = all.clone();
    OUT.borrow_mut().retain(|w| alive(*w));
    LARGE.borrow_mut().retain(|w| alive(*w));
    SAVED_RECTS.borrow_mut().retain(|(w, _)| alive(*w));
    let here: Vec<(isize, isize)> = all.into_iter().filter(|w| front.contains(w)).map(|w| (w, screen_of(w))).collect();
    let mut screens: Vec<isize> = here.iter().map(|h| h.1).collect();
    screens.sort_few();
    screens.dedup();
    for m in screens {
        let mine: Vec<HWND> = here.iter().filter(|h| h.1 == m).take(MOST).map(|h| HWND(h.0 as *mut _)).collect();
        let Some(work) = mine.first().and_then(|w| super::place::work_of(*w)) else { continue };
        let tall = work.bottom - work.top > work.right - work.left;
        let parts = own_parts(m, &mine).unwrap_or_else(|| cells(LAYOUT.get(), mine.len(), PART.get(), tall));
        for (w, c) in mine.iter().zip(parts) {
            let id = w.0 as isize;
            // SAFETY: plain question.
            if unsafe { IsZoomed(*w) }.as_bool() && known.contains(&id) {
                // Its room stays free until it comes back.
                if !LARGE.borrow().contains(&id) {
                    LARGE.borrow_mut().push(id);
                }
                continue;
            }
            // Capture original pre-tiled rect once before moving the window (`71-19`).
            if !SAVED_RECTS.borrow().iter().any(|(k, _)| *k == id) {
                let mut orig = RECT::default();
                if unsafe { GetWindowRect(*w, &mut orig) }.is_ok() && orig.right > orig.left && orig.bottom > orig.top {
                    SAVED_RECTS.borrow_mut().push((id, orig));
                }
            }
            super::place::tile_into(*w, c, s(GAP.get() as f32) as f32);
        }
    }
}

/// The front window changed its place or size. `true` = it was maximized and is not any more: arrange again.
pub fn restored(h: HWND) -> bool {
    let id = h.0 as isize;
    // SAFETY: plain question.
    if !LARGE.borrow().contains(&id) || unsafe { IsZoomed(h) }.as_bool() {
        return false;
    }
    LARGE.borrow_mut().retain(|w| *w != id);
    true
}

/// Leave this window alone from now on.
pub fn leave_out(h: HWND) {
    let id = h.0 as isize;
    if !OUT.borrow().contains(&id) {
        OUT.borrow_mut().push(id);
    }
}

/// Take the front window out of the arrangement, or back in.
pub fn toggle_out(h: HWND) {
    let id = h.0 as isize;
    let mut o = OUT.borrow_mut();
    match o.iter().position(|w| *w == id) {
        Some(i) => {
            o.remove(i);
            // With a turn it is known, and its window rule is not asked again.
            if !TURNS.borrow().contains(&id) {
                TURNS.borrow_mut().push(id);
            }
        }
        None => o.push(id),
    }
}

/// The front window takes the first place, which is the large one in "One large window".
pub fn to_first(h: HWND) {
    let id = h.0 as isize;
    let m = screen_of(id);
    let mut t = TURNS.borrow_mut();
    let Some(i) = t.iter().position(|w| *w == id) else { return };
    if let Some(first) = t.iter().position(|w| screen_of(*w) == m && takes_part(HWND(*w as *mut _))) {
        t.swap(first, i);
        OWN.take();
    }
}

/// `true` = the window takes part, so the layouts at the top edge are not offered.
pub fn drag_start(h: HWND) -> bool {
    let mut r = RECT::default();
    // SAFETY: `r` lives for the call.
    let ours = TURNS.borrow().contains(&(h.0 as isize)) && takes_part(h) && unsafe { GetWindowRect(h, &mut r) }.is_ok();
    if ours {
        aether_core::motion::cancel_glide(h);
        DRAG.set(Some((h.0 as isize, r)));
    }
    ours
}

/// The window was let go: resized = the edge moves along; dropped onto another one = the two swap.
pub fn drag_end(h: HWND) {
    let Some((id, was)) = DRAG.take().filter(|d| d.0 == h.0 as isize) else { return };
    let (mut now, mut p) = (RECT::default(), POINT::default());
    // SAFETY: both live for the calls.
    let m = unsafe {
        if GetWindowRect(h, &mut now).is_err() || GetCursorPos(&mut p).is_err() {
            return;
        }
        MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST).0 as isize
    };
    let resized = (was.right - was.left, was.bottom - was.top) != (now.right - now.left, now.bottom - now.top);
    let mine: Vec<isize> = TURNS.borrow().iter().copied().filter(|w| screen_of(*w) == m && takes_part(HWND(*w as *mut _))).collect();
    if resized && LAYOUT.get() == Layout::Main {
        let Some(work) = super::place::work_of(h) else { return };
        let tall = work.bottom - work.top > work.right - work.left;
        let sides = |r: &RECT| if tall { [r.top, r.bottom] } else { [r.left, r.right] };
        if let Some(e) = moved_edge(mine.first() == Some(&id), sides(&was), sides(&now), sides(&work)) {
            PART.set(e);
        }
    }
    if !resized {
        let under = mine.iter().copied().find(|w| {
            let mut r = RECT::default();
            // SAFETY: `r` lives for the call.
            *w != id && unsafe { GetWindowRect(HWND(*w as *mut _), &mut r) }.is_ok() && p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
        });
        let mut t = TURNS.borrow_mut();
        if let Some((a, b)) = t.iter().position(|w| *w == id).zip(under.and_then(|u| t.iter().position(|w| *w == u))) {
            let (x, y) = (t[a], t[b]);
            t.swap(a, b);
            // Each gets the part of the other.
            OWN.with_borrow_mut(|o| {
                for p in o.iter_mut().flat_map(|s| s.1.iter_mut()) {
                    p.0 = if p.0 == x { y } else if p.0 == y { x } else { p.0 };
                }
            });
        }
    }
}
