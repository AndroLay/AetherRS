//! Windows side by side share their edges: pulling at one moves the other windows along it too. With Alt only the one
//! window changes, and it leaves its group.
//!
//! Nothing here runs unless an edge is being pulled. Windows tells about every step of that; the others follow at most
//! sixty times a second and are not waited for.

use std::time::{Duration, Instant};
use aether_schema::snap_sets::{Px, room, shared_edge};
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::s;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MENU};

use super::slots::{hit_test, monitor_and_frame, set_area, takes_area};
use super::{groups, tiling};

/// Edges this far from each other are one line, besides the gap between windows.
const NEAR: f32 = 8.0;
const STEP: Duration = Duration::from_millis(16);

struct Pull {
    /// The windows without their invisible frames, as they were; the pulled one is the first.
    was: Vec<Px>,
    wins: Vec<HWND>,
    /// The invisible frame of each: left, top, right, bottom.
    frame: Vec<Px>,
    /// The edges that move, and how far they may: at most one line in each direction.
    lines: Vec<(Vec<(usize, usize)>, (i32, i32))>,
    /// The window is one of a group or of an arranged screen.
    linked: bool,
    last: Instant,
}

thread_local! {
    static PULL: RefCell<Option<Pull>> = const { RefCell::new(None) };
}

fn px(r: &RECT) -> Px {
    [r.left, r.top, r.right, r.bottom]
}

fn frame_of(w: HWND) -> Option<(Px, Px)> {
    let (_, wr, fr) = monitor_and_frame(w)?;
    let (o, i) = (px(&wr), px(&fr));
    Some((i, [i[0] - o[0], i[1] - o[1], o[2] - i[2], o[3] - i[3]]))
}

/// The smallest visible size the window allows.
fn least(w: HWND, frame: &Px) -> [i32; 2] {
    // SAFETY: plain numbers; Windows copies the structure to the other program and back; a hung one is given up.
    let m = unsafe {
        let small = POINT { x: GetSystemMetrics(SM_CXMINTRACK), y: GetSystemMetrics(SM_CYMINTRACK) };
        let mut m = MINMAXINFO { ptMinTrackSize: small, ptMaxTrackSize: POINT { x: i32::MAX, y: i32::MAX }, ..Default::default() };
        SendMessageTimeoutW(w, WM_GETMINMAXINFO, WPARAM(0), LPARAM(&raw mut m as isize), SMTO_ABORTIFHUNG | SMTO_BLOCK, 40, None);
        m.ptMinTrackSize
    };
    [m.x - frame[0] - frame[2], m.y - frame[1] - frame[3]]
}

fn alt() -> bool {
    // SAFETY: a plain question about the keyboard.
    unsafe { GetAsyncKeyState(VK_MENU.0 as i32) < 0 }
}

/// The user took hold of the window. `true` = at an edge, so its size changes and it isn't moved.
pub fn start(w: HWND) -> bool {
    PULL.set(None);
    let mut pt = POINT::default();
    // SAFETY: the output is ours.
    let _ = unsafe { GetCursorPos(&mut pt) };
    let sides: &[usize] = match hit_test(w, pt) {
        Some(HTLEFT) => &[0],
        Some(HTRIGHT) => &[2],
        Some(HTTOP) => &[1],
        Some(HTBOTTOM) => &[3],
        Some(HTTOPLEFT) => &[0, 1],
        Some(HTTOPRIGHT) => &[2, 1],
        Some(HTBOTTOMLEFT) => &[0, 3],
        Some(HTBOTTOMRIGHT) => &[2, 3],
        _ => return false,
    };
    let (mut wins, gap) = match tiling::beside(w) {
        Some(all) => (all, tiling::gap()),
        None => (groups::partners(w, false).into_iter().map(|p| p.0).collect(), 0),
    };
    wins.retain(|o| *o != w && takes_area(*o));
    let linked = !wins.is_empty();
    wins.insert(0, w);
    let found: Vec<(HWND, (Px, Px))> = wins.into_iter().filter_map(|w| Some((w, frame_of(w)?))).collect();
    let (wins, (was, frame)): (Vec<_>, (Vec<_>, Vec<_>)) = found.into_iter().unzip();
    if wins.first() != Some(&w) {
        return true;
    }
    let edges: Vec<_> = sides.iter().map(|side| shared_edge(&was, 0, *side, s(NEAR) + gap)).filter(|e| !e.is_empty()).collect();
    let small: Vec<[i32; 2]> = if edges.is_empty() {
        Vec::new()
    } else {
        (0..wins.len()).map(|i| if edges.iter().flatten().any(|e| e.0 == i) { least(wins[i], &frame[i]) } else { [0; 2] }).collect()
    };
    let lines = edges.into_iter().map(|e| { let r = room(&was, &e, &small); (e, r) }).collect();
    PULL.set(Some(Pull { was, wins, frame, lines, linked, last: Instant::now() }));
    true
}

impl Pull {
    /// Where every window belongs now that the pulled one is at `now`.
    fn places(&self, now: &Px) -> Vec<Px> {
        let mut out = self.was.clone();
        out[0] = *now;
        for (edges, (lo, hi)) in &self.lines {
            let side = edges[0].1;
            let by = (now[side] - self.was[0][side]).clamp(*lo, *hi);
            for &(i, s) in edges {
                out[i][s] = self.was[i][s] + by;
            }
        }
        out
    }

    fn moves(&self, i: usize) -> bool {
        self.lines.iter().any(|l| l.0.iter().any(|e| e.0 == i))
    }

    fn put(&self, i: usize, to: &Px) {
        let f = &self.frame[i];
        let (x, y) = (to[0] - f[0], to[1] - f[1]);
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS;
        // SAFETY: the window may be gone or busy; it isn't waited for.
        unsafe {
            let _ = SetWindowPos(self.wins[i], None, x, y, to[2] + f[2] - x, to[3] + f[3] - y, flags);
        }
    }

    /// The pulled window now, by its outer rectangle: what the user sees can lag a frame behind.
    fn now(&self) -> Option<Px> {
        let (mut r, f) = (RECT::default(), &self.frame[0]);
        // SAFETY: the output is ours.
        unsafe { GetWindowRect(self.wins[0], &mut r) }.ok()?;
        Some([r.left + f[0], r.top + f[1], r.right - f[2], r.bottom - f[3]])
    }
}

/// A window changed its place. Costs one comparison unless it is the one being pulled.
pub fn follow(w: HWND) {
    if !PULL.with_borrow(|p| p.as_ref().is_some_and(|p| p.wins[0] == w && !p.lines.is_empty() && p.last.elapsed() >= STEP)) {
        return;
    }
    // Taken out while windows are moved, because that can call back here.
    let Some(mut p) = PULL.take() else { return };
    let to = if alt() { Some(p.was.clone()) } else { p.now().map(|n| p.places(&n)) };
    if let Some(to) = to {
        (1..to.len()).filter(|i| p.moves(*i)).for_each(|i| p.put(i, &to[i]));
    }
    p.last = Instant::now();
    PULL.set(Some(p));
}

/// The edge was let go. `false` = no edge was pulled.
pub fn end(w: HWND) -> bool {
    let Some(p) = PULL.take().filter(|p| p.wins[0] == w) else { return false };
    finish(&p, w);
    true
}

fn finish(p: &Pull, w: HWND) {
    let Some(now) = p.now().filter(|n| p.linked && *n != p.was[0]) else { return };
    if alt() {
        (1..p.was.len()).filter(|i| p.moves(*i)).for_each(|i| p.put(i, &p.was[i]));
        if !tiling::left_alone(w) {
            set_area(w, None);
        }
        return;
    }
    let to = p.places(&now);
    // The pulled one too: it may have gone further than the others allow.
    (0..to.len()).filter(|i| if *i == 0 { to[0] != now } else { p.moves(*i) }).for_each(|i| p.put(i, &to[i]));
    if tiling::reshaped(&p.wins, &to) {
        return;
    }
    let Some(work) = super::place::work_of(w) else { return };
    let (cx, cy) = ((work.right - work.left).max(1) as f32, (work.bottom - work.top).max(1) as f32);
    for (h, r) in p.wins.iter().zip(&to) {
        let part = |v: i32, from: i32, size: f32| ((v - from) as f32 / size).clamp(0.0, 1.0);
        set_area(*h, Some([part(r[0], work.left, cx), part(r[1], work.top, cy), part(r[2], work.left, cx), part(r[3], work.top, cy)]));
    }
}
