//! Using a window that draws itself without a mouse: Tab and Shift+Tab go from place to place, Enter or the space bar
//! uses the one with the frame, the arrow keys move a slider, and the menu key is a right click.
//!
//! A window gets this from `Canvas::blit_with`, which knows its places anyway. Until the first Tab nothing is kept and
//! nothing is calculated. Any other key, and the mouse, end it again; then Enter and the space bar mean what they mean in
//! that program. A window that uses Tab itself for a moment (the cells of a time) says so with `took`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VIRTUAL_KEY, VK_APPS, VK_CAPITAL, VK_CONTROL, VK_DOWN, VK_LEFT, VK_MENU, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP,
};

use crate::uia::{Area, Role};

/// Something on the picture that reacts to the mouse. What comes later in the list lies above.
pub(crate) struct Place {
    pub id: i32,
    /// `None` = only for the mouse. It still covers what is below it.
    pub role: Option<Role>,
    pub at: Area,
}

/// A place that can be reached, and the point where a click reaches it.
#[derive(Clone, Copy)]
struct Stop {
    id: i32,
    role: Role,
    at: Area,
    spot: (f32, f32),
}

#[derive(Default)]
struct Walk {
    on: bool,
    /// Steps the next picture still has to take: only it knows what is there.
    steps: i32,
    here: Option<(i32, Area)>,
    stops: Vec<Stop>,
    scale: f32,
    /// The character of a key that was used here. It comes as a message of its own.
    eat: Option<u16>,
    /// Clicks that came from here and are still on their way.
    ours: u32,
}

thread_local! {
    static WALKS: RefCell<HashMap<isize, Walk>> = RefCell::default();
    static TOOK: Cell<bool> = const { Cell::new(false) };
}

fn with<R>(h: HWND, f: impl FnOnce(&mut Walk) -> R) -> Option<R> {
    WALKS.with(|w| w.borrow_mut().get_mut(&(h.0 as isize)).map(f))
}

fn again(h: HWND) {
    crate::uia::redraw(h);
}

fn inside(a: &Area, (x, y): (f32, f32)) -> bool {
    x >= a[0] && x <= a[2] && y >= a[1] && y <= a[3]
}

/// The places a click can reach: a large one may have a small button in its middle, and a question covers everything.
fn stops(all: &[Place]) -> Vec<Stop> {
    let one = |(n, p): (usize, &Place)| {
        let role = p.role?;
        let [l, t, r, b] = p.at;
        if role == Role::Text || r - l < 2.0 || b - t < 2.0 {
            return None;
        }
        let at = |x: f32, y: f32| (l + (r - l) * x, t + (b - t) * y);
        let spots = [at(0.5, 0.5), at(0.25, 0.5), at(0.75, 0.5), at(0.05, 0.5), at(0.95, 0.5), at(0.5, 0.1), at(0.5, 0.9)];
        let spot = spots.into_iter().find(|&s| !all[n + 1..].iter().any(|o| inside(&o.at, s)))?;
        Some(Stop { id: p.id, role, at: p.at, spot })
    };
    all.iter().enumerate().filter_map(one).collect()
}

/// Where the frame is after so many steps. A place that is gone gives its turn to the nearest one.
fn walked(stops: &[Stop], here: Option<(i32, Area)>, steps: i32) -> Option<usize> {
    let n = stops.len() as i32;
    if n == 0 {
        return None;
    }
    let Some((id, at)) = here else {
        return Some(if steps < 0 { steps } else { (steps - 1).max(0) }.rem_euclid(n) as usize);
    };
    let far = |s: &Stop| {
        let (x, y) = (s.at[0] + s.at[2] - at[0] - at[2], s.at[1] + s.at[3] - at[1] - at[3]);
        // The same thing wins, wherever it went.
        (s.id != id, x * x + y * y)
    };
    let nearest = (0..stops.len()).min_by(|&a, &b| {
        let (a, b) = (far(&stops[a]), far(&stops[b]));
        a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
    })?;
    Some((nearest as i32 + steps).rem_euclid(n) as usize)
}

/// A new picture: the place that gets the frame. `all` is only asked while somebody walks.
pub(crate) fn shown(h: HWND, scale: f32, all: impl FnOnce() -> Vec<Place>) -> Option<(i32, Area)> {
    if h.0.is_null() {
        return None;
    }
    WALKS.with(|w| {
        let mut w = w.borrow_mut();
        let w = w.entry(h.0 as isize).or_default();
        w.scale = scale;
        if !w.on {
            return None;
        }
        w.stops = stops(&all());
        let i = walked(&w.stops, w.here, std::mem::take(&mut w.steps))?;
        w.here = Some((w.stops[i].id, w.stops[i].at));
        w.here
    })
}

/// The window is gone.
pub(crate) fn gone(h: HWND) {
    WALKS.with(|w| w.borrow_mut().remove(&(h.0 as isize)));
}

/// This window has told its places.
pub(crate) fn offered(h: HWND) -> bool {
    WALKS.with(|w| w.borrow().contains_key(&(h.0 as isize)))
}

/// Said by a window that used the Tab key for something of its own, while it handles that key.
pub fn took() {
    TOOK.set(true);
}

/// Starts at the first place, for a window that needs its Tab key for its text.
pub fn start(h: HWND) {
    let there = with(h, |w| (w.on, w.here, w.steps) = (true, None, 1));
    if there.is_some() {
        again(h);
    }
}

/// Forgets where the frame was, for a window that is hidden and shown again with something else in it.
pub fn rest(h: HWND) {
    with(h, |w| *w = Walk::default());
}

/// Another part of the window has the keyboard now.
pub fn leave(h: HWND) {
    let was = with(h, |w| {
        w.here = None;
        std::mem::take(&mut w.on)
    });
    if was == Some(true) {
        again(h);
    }
}

/// So many places on, for a window whose arrow keys go from button to button.
pub fn step(h: HWND, n: i32) {
    if walking(h) {
        with(h, |w| w.steps += n);
        again(h);
    }
}

/// The frame goes to a place that the next picture has, for a window that shows another page now.
pub fn go(h: HWND, id: i32) {
    with(h, |w| {
        if w.on {
            (w.here, w.steps) = (Some((id, [0.0; 4])), 0);
        }
    });
}

/// Which place has the frame.
pub fn here(h: HWND) -> Option<i32> {
    with(h, |w| w.here.filter(|_| w.on).map(|p| p.0)).flatten()
}

/// The frame is shown, so the Tab key belongs to it.
pub fn walking(h: HWND) -> bool {
    with(h, |w| w.on) == Some(true)
}

/// Whether `f`, which gives the window its Tab, came to `took`. Then the frame goes.
pub(crate) fn asked<R>(h: HWND, f: impl FnOnce() -> R) -> (R, bool) {
    TOOK.set(false);
    let r = f();
    let took = TOOK.replace(false);
    if took && with(h, |w| std::mem::take(&mut w.on)) == Some(true) {
        again(h);
    }
    (r, took)
}

/// The mouse was pressed: the frame goes, and the next Tab starts from there.
pub(crate) fn mouse(h: HWND, lp: LPARAM) {
    let was = with(h, |w| {
        if w.ours > 0 {
            w.ours -= 1;
            return false;
        }
        let k = w.scale.max(0.1);
        let (x, y) = (f32::from(lp.0 as i16) / k, f32::from((lp.0 >> 16) as i16) / k);
        w.here = Some((0, [x, y, x, y]));
        std::mem::take(&mut w.on)
    });
    if was == Some(true) {
        again(h);
    }
}

/// Clicks at a point in the units of the picture.
fn click(h: HWND, (x, y): (f32, f32), scale: f32, down: u32, up: u32) {
    let (x, y) = ((x * scale) as i32, (y * scale) as i32);
    let at = LPARAM(((y as u16 as u32) << 16 | x as u16 as u32) as isize);
    for (m, w) in [(WM_MOUSEMOVE, 0), (down, 1), (up, 0)] {
        // SAFETY: plain numbers to our own window.
        let _ = unsafe { PostMessageW(Some(h), m, WPARAM(w), at) };
    }
}

/// The point of a slider for a part of its way, 0 to 1. A tall one has its largest value at the top.
pub(crate) fn slider_spot(at: Area, part: f32) -> (f32, f32) {
    let (w, t) = (at[2] - at[0], at[3] - at[1]);
    let part = part.clamp(0.0, 1.0);
    if w >= t {
        (at[0] + (w * part).clamp(0.5, (w - 0.5).max(0.5)), at[1] + t / 2.0)
    } else {
        (at[0] + w / 2.0, at[1] + (t * (1.0 - part)).clamp(0.5, (t - 0.5).max(0.5)))
    }
}

/// A message about the keyboard for window `h`, also from a text box in it. True = it was used here.
pub fn key(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> bool {
    let code = wp.0 as u16;
    if m == WM_CHAR {
        return with(h, |w| w.eat.take() == Some(code)) == Some(true);
    }
    if m != WM_KEYDOWN {
        return false;
    }
    let vk = VIRTUAL_KEY(code);
    // SAFETY: a plain question about the keyboard.
    let held = |k: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(k.0)) } < 0;
    if matches!(vk, VK_SHIFT | VK_CONTROL | VK_MENU | VK_CAPITAL) || held(VK_CONTROL) {
        return false;
    }
    enum Then {
        Nothing,
        Draw,
        Click((f32, f32), f32, bool),
    }
    let (used, then) = with(h, |w| {
        w.eat = None;
        if vk == VK_TAB {
            w.eat = Some(code);
            let step = if held(VK_SHIFT) { -1 } else { 1 };
            if w.on || w.here.is_none() {
                w.steps += step;
            }
            w.on = true;
            return (true, Then::Draw);
        }
        if !w.on {
            return (false, Then::Nothing);
        }
        let stop = w.here.and_then(|(id, at)| w.stops.iter().find(|s| s.id == id && s.at == at)).copied();
        let Some(stop) = stop else {
            w.on = false;
            return (false, Then::Draw);
        };
        let way = match vk {
            VK_LEFT | VK_DOWN => -0.05,
            VK_RIGHT | VK_UP => 0.05,
            _ => 0.0,
        };
        match (vk, stop.role) {
            (_, Role::Slider(v, least, most)) if way != 0.0 && most > least => {
                w.ours += 1;
                let part = ((v - least) / (most - least)) as f32 + way;
                (true, Then::Click(slider_spot(stop.at, part), w.scale, false))
            }
            (VK_RETURN | VK_SPACE, role) => {
                w.eat = Some(code);
                // Holding the key is still one click, and a slider has its arrow keys.
                if lp.0 & (1 << 30) != 0 || matches!(role, Role::Slider(..)) {
                    return (true, Then::Nothing);
                }
                w.ours += 1;
                (true, Then::Click(stop.spot, w.scale, false))
            }
            (VK_APPS, _) => (true, Then::Click(stop.spot, w.scale, true)),
            _ => {
                w.on = false;
                (false, Then::Draw)
            }
        }
    })
    .unwrap_or((false, Then::Nothing));
    match then {
        Then::Nothing => {}
        Then::Draw => again(h),
        Then::Click(at, scale, false) => click(h, at, scale, WM_LBUTTONDOWN, WM_LBUTTONUP),
        Then::Click(at, scale, true) => click(h, at, scale, WM_RBUTTONDOWN, WM_RBUTTONUP),
    }
    used
}

/// A screen reader used `id`: a click where nothing lies above it, or on that part of a slider.
pub(crate) fn press(h: HWND, all: &[Place], id: i32, scale: f32, part: Option<f32>) {
    let Some(at) = all.iter().find(|p| p.id == id).map(|p| p.at) else { return };
    let free = || stops(all).iter().find(|s| s.id == id).map_or(((at[0] + at[2]) / 2.0, (at[1] + at[3]) / 2.0), |s| s.spot);
    let spot = part.map_or_else(free, |p| slider_spot(at, p));
    with(h, |w| w.ours += 1);
    click(h, spot, scale, WM_LBUTTONDOWN, WM_LBUTTONUP);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(id: i32, at: Area) -> Place {
        Place { id, role: Some(Role::Button), at }
    }

    #[test]
    fn tab_goes_round_and_back() {
        let s = stops(&[place(1, [0.0, 0.0, 10.0, 10.0]), place(2, [20.0, 0.0, 30.0, 10.0]), place(3, [0.0, 20.0, 10.0, 30.0])]);
        assert_eq!((walked(&s, None, 1), walked(&s, None, -1), walked(&s, None, 2)), (Some(0), Some(2), Some(1)));
        let at = |i: usize| Some((s[i].id, s[i].at));
        assert_eq!((walked(&s, at(2), 1), walked(&s, at(0), -1), walked(&s, at(1), 0)), (Some(0), Some(2), Some(1)));
        // The place is gone, or it was a click of the mouse: the nearest one is next.
        assert_eq!(walked(&s, Some((9, [21.0, 2.0, 21.0, 2.0])), 0), Some(1));
        assert_eq!(walked(&[], None, 1), None);
    }

    #[test]
    fn what_is_covered_is_left_out() {
        let row = place(1, [0.0, 0.0, 100.0, 20.0]);
        let button = place(2, [40.0, 0.0, 60.0, 20.0]);
        let s = stops(&[row, button]);
        assert_eq!(s.iter().map(|s| (s.id, s.spot)).collect::<Vec<_>>(), [(1, (25.0, 10.0)), (2, (50.0, 10.0))]);
        let question = Place { id: 0, role: None, at: [0.0, 0.0, 500.0, 500.0] };
        let s = stops(&[place(1, [0.0, 0.0, 100.0, 20.0]), question, place(3, [10.0, 10.0, 90.0, 40.0])]);
        assert_eq!(s.iter().map(|s| s.id).collect::<Vec<_>>(), [3]);
    }

    #[test]
    fn a_slider_is_pressed_where_its_value_is() {
        assert_eq!(slider_spot([10.0, 0.0, 110.0, 20.0], 0.25), (35.0, 10.0));
        assert_eq!(slider_spot([10.0, 0.0, 110.0, 20.0], 2.0), (109.5, 10.0));
        assert_eq!(slider_spot([0.0, 0.0, 10.0, 100.0], 0.25), (5.0, 75.0));
    }
}
