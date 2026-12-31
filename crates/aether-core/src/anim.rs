//! High-refresh-rate (60Hz–240Hz+) frame pacing, animation presets (`Quality` / `Performance` / `Off`),
//! and easing primitives shared across AetherRS.
//!
//! - `AnimPreset`:
//!   - `Off` (0): disables all UI animations (0 ms, zero timers, zero timer boost).
//!   - `Performance` (1): crisp, fast, lightweight transitions (default).
//!   - `Quality` (2): rich, satisfying springy/fluid transitions on every surface at native monitor Hz.
//! - `frame_ms()`: queries the active display's refresh rate (cached 5 s) and returns `4..=16 ms`.
//! - `boost_begin()` / `boost_end()`: reference-counted `timeBeginPeriod(1)` / `timeEndPeriod(1)`
//!   active ONLY while an animation is running (zero idle CPU / battery overhead).

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering};
use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::{EnumDisplaySettingsW, DEVMODEW, ENUM_CURRENT_SETTINGS};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, PostMessageW, SetTimer, WM_TIMER};

#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(uperiod: u32) -> u32;
    fn timeEndPeriod(uperiod: u32) -> u32;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum AnimPreset {
    Off = 0,
    Performance = 1,
    Quality = 2,
}

static PRESET: AtomicU8 = AtomicU8::new(AnimPreset::Performance as u8);
static CACHED_MS: AtomicU32 = AtomicU32::new(8);
static CACHED_AT: AtomicU64 = AtomicU64::new(0);
static BOOST_REF: AtomicU32 = AtomicU32::new(0);

pub fn preset() -> AnimPreset {
    match PRESET.load(Ordering::Relaxed) {
        0 => AnimPreset::Off,
        2 => AnimPreset::Quality,
        _ => AnimPreset::Performance,
    }
}

pub fn set_preset(p: AnimPreset) {
    PRESET.store(p as u8, Ordering::Relaxed);
}

pub fn set_preset_str(s: &str) {
    let t = s.trim();
    let p = if t.eq_ignore_ascii_case("off") || t == "0" {
        AnimPreset::Off
    } else if t.eq_ignore_ascii_case("quality") || t == "2" {
        AnimPreset::Quality
    } else {
        AnimPreset::Performance
    };
    set_preset(p);
}

#[inline]
pub fn is_enabled() -> bool {
    preset() != AnimPreset::Off
}

#[inline]
pub fn is_quality() -> bool {
    preset() == AnimPreset::Quality
}

/// Scale a base duration in ms according to the active preset (Off -> 0, Performance -> 1.0x, Quality -> 1.25x).
#[inline]
pub fn scale_ms(base_ms: f32) -> f32 {
    match preset() {
        AnimPreset::Off => 0.0,
        AnimPreset::Performance => base_ms,
        AnimPreset::Quality => base_ms * 1.25,
    }
}

/// Returns the ideal animation timer interval in milliseconds matching the current monitor refresh rate.
pub fn frame_ms() -> u32 {
    // SAFETY: only a question to Windows.
    let now = unsafe { GetTickCount64() };
    let last = CACHED_AT.load(Ordering::Relaxed);
    if last != 0 && now.saturating_sub(last) < 5_000 {
        return CACHED_MS.load(Ordering::Relaxed);
    }
    // SAFETY: plain numbers, for which zeros are valid.
    let mut dm: DEVMODEW = unsafe { std::mem::zeroed() };
    dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    // SAFETY: the output is ours and lives for the call.
    let hz = if unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() }
        && dm.dmDisplayFrequency >= 30
        && dm.dmDisplayFrequency <= 1000
    {
        dm.dmDisplayFrequency
    } else {
        60
    };
    let ms = (1000 / hz).clamp(4, 16);
    CACHED_MS.store(ms, Ordering::Relaxed);
    CACHED_AT.store(now, Ordering::Relaxed);
    ms
}

/// Raise Windows timer resolution to 1 ms while an animation is active.
pub fn boost_begin() {
    if !is_enabled() {
        return;
    }
    if BOOST_REF.fetch_add(1, Ordering::AcqRel) == 0 {
        // SAFETY: given back by `timeEndPeriod` when this goes.
        unsafe {
            timeBeginPeriod(1);
        }
    }
}

/// Release one active animation reference; restores default OS timer resolution when count reaches 0.
pub fn boost_end() {
    loop {
        let cur = BOOST_REF.load(Ordering::Acquire);
        if cur == 0 {
            return;
        }
        if BOOST_REF
            .compare_exchange_weak(cur, cur - 1, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            if cur == 1 {
                // SAFETY: belongs to the `timeBeginPeriod` when this was made.
                unsafe {
                    timeEndPeriod(1);
                }
            }
            return;
        }
    }
}

#[inline]
pub fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

#[inline]
pub fn ease_out_quart(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u * u
}

/// Subtle spring overshoot ease-out used in `Quality` mode for satisfying tactile pop.
#[inline]
pub fn ease_out_back(t: f32, overshoot: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let u = t - 1.0;
    1.0 + (overshoot + 1.0) * u * u * u + overshoot * u * u
}

/// Panel easing curve adapting to active preset: Quality = gentle spring, Performance = quartic ease-out, Off = instant.
#[inline]
pub fn ease_panel(t: f32) -> f32 {
    match preset() {
        AnimPreset::Off => 1.0,
        AnimPreset::Performance => ease_out_quart(t),
        AnimPreset::Quality => ease_out_back(t, 0.42),
    }
}

/// Frame-rate-independent exponential smoothing (`dt` in seconds).
#[inline]
pub fn exp_smooth(cur: f32, target: f32, speed: f32, dt: f32) -> f32 {
    if !is_enabled() {
        return target;
    }
    let spd = if is_quality() { speed * 0.82 } else { speed };
    let alpha = 1.0 - (-spd * dt.clamp(0.001, 0.05)).exp();
    cur + (target - cur) * alpha
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easings_endpoints() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert_eq!(ease_out_quart(0.0), 0.0);
        assert_eq!(ease_out_quart(1.0), 1.0);
        assert!(ease_out_cubic(0.5) > 0.8);
    }

    #[test]
    fn frame_ms_in_bounds() {
        let ms = frame_ms();
        assert!((4..=16).contains(&ms));
    }
}

// ---------------------------------------------------------------- a beat for every frame of the screen
//
// A Windows timer is never faster than 10 ms and knows nothing about the screen, so on 120 Hz and more some frames were
// drawn twice and others not at all. Here a thread waits for the screen itself and posts `WM_TIMER` with the number the
// window knows already. It only lives while something moves.

#[link(name = "dwmapi")]
extern "system" {
    fn DwmFlush() -> i32;
}

struct Beat {
    hwnd: isize,
    id: usize,
    /// When the last message was posted; `None` = the window has taken it.
    posted: Option<std::time::Instant>,
}

struct Beats {
    now: Vec<Beat>,
    /// Ended while a message was still on its way: that one is dropped.
    late: Vec<(isize, usize)>,
    alive: bool,
}

static BEATS: std::sync::Mutex<Beats> = std::sync::Mutex::new(Beats { now: Vec::new(), late: Vec::new(), alive: false });

fn beats() -> std::sync::MutexGuard<'static, Beats> {
    BEATS.lock().unwrap_or_else(|e| e.into_inner())
}

/// `WM_TIMER` with this number for every frame, until `beat_end`. Asking twice is harmless.
/// The message loop has to call `beat_taken`.
pub fn beat(hwnd: HWND, id: usize) {
    let mut b = beats();
    let key = hwnd.0 as isize;
    if !b.now.iter().any(|x| x.hwnd == key && x.id == id) {
        b.now.push(Beat { hwnd: key, id, posted: None });
    }
    if !b.alive {
        b.alive = std::thread::Builder::new().name("frames".into()).stack_size(64 * 1024).spawn(beat_thread).is_ok();
        if !b.alive {
            // SAFETY: an ordinary timer instead.
            unsafe { SetTimer(Some(hwnd), id, frame_ms(), None) };
        }
    }
}

pub fn beat_end(hwnd: HWND, id: usize) {
    let mut b = beats();
    let key = hwnd.0 as isize;
    if let Some(i) = b.now.iter().position(|x| x.hwnd == key && x.id == id) {
        if b.now.swap_remove(i).posted.is_some() && b.late.len() < 32 {
            b.late.push((key, id));
        }
    }
    drop(b);
    // SAFETY: only if the thread could not start is there a timer; otherwise this does nothing.
    let _ = unsafe { KillTimer(Some(hwnd), id) };
}

/// The message loop has taken a `WM_TIMER`. False = the animation it belonged to is over; don't dispatch it.
pub fn beat_taken(hwnd: HWND, id: usize) -> bool {
    let mut b = beats();
    let key = hwnd.0 as isize;
    if let Some(i) = b.late.iter().position(|x| *x == (key, id)) {
        b.late.swap_remove(i);
        return false;
    }
    if let Some(x) = b.now.iter_mut().find(|x| x.hwnd == key && x.id == id) {
        x.posted = None;
    }
    true
}

fn beat_thread() {
    // The next animation often begins right after the last one: wait a moment before leaving.
    let mut idle = 0;
    loop {
        let t0 = std::time::Instant::now();
        // SAFETY: waits for the next frame of the screen.
        let ok = unsafe { DwmFlush() } >= 0;
        // Without a screen that shows something it returns at once.
        if !ok || t0.elapsed().as_micros() < 1_000 {
            std::thread::sleep(std::time::Duration::from_millis(u64::from(frame_ms())));
        }
        let mut b = beats();
        if b.now.is_empty() {
            idle += 1;
            if idle > 60 {
                b.alive = false;
                return;
            }
            continue;
        }
        idle = 0;
        b.now.retain_mut(|x| {
            // A window that is busy gets no second message. After a while it does: a menu may have eaten the first.
            if x.posted.is_some_and(|p| p.elapsed().as_millis() < 50) {
                return true;
            }
            x.posted = Some(std::time::Instant::now());
            // SAFETY: a window that is gone makes the call fail, and its beat ends.
            unsafe { PostMessageW(Some(HWND(x.hwnd as *mut _)), WM_TIMER, WPARAM(x.id), LPARAM(0)) }.is_ok()
        });
    }
}

/// Part of the way to go in `dt` milliseconds, when it is `part` of it in 15 ms. The same speed on every screen.
#[inline]
pub fn part_in(part: f32, dt: f32) -> f32 {
    1.0 - (1.0 - part.clamp(0.0, 0.999)).powf(dt.max(0.0) / 15.0)
}

/// Milliseconds since the last call for this clock, for one step of an animation. A new animation begins with one frame.
pub struct FrameClock(std::cell::Cell<Option<std::time::Instant>>);

impl FrameClock {
    pub const fn new() -> Self {
        Self(std::cell::Cell::new(None))
    }
    pub fn start(&self) {
        self.0.set(None);
    }
    pub fn step(&self) -> f32 {
        let now = std::time::Instant::now();
        let dt = self.0.replace(Some(now)).map_or(frame_ms() as f32, |t| now.duration_since(t).as_secs_f32() * 1000.0);
        dt.clamp(1.0, 50.0) // after a pause it goes on, it doesn't jump
    }
}

impl Default for FrameClock {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------- the same without a window of one's own

thread_local! {
    static FRAME_WND: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    static FRAME_FNS: std::cell::RefCell<Vec<fn() -> bool>> = const { std::cell::RefCell::new(Vec::new()) };
}

const FRAME_ID: usize = 1;

/// Call `f` on this thread for every frame until it returns false. Works with any message loop.
/// False = it could not be arranged; the caller goes to the end of its animation at once.
pub fn on_frames(f: fn() -> bool) -> bool {
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, RegisterClassW, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSW};
    let mut h = HWND(FRAME_WND.with(|w| w.get()) as *mut _);
    if h.0.is_null() {
        // SAFETY: a plain window that is never shown; it goes with its thread.
        unsafe {
            let class = WNDCLASSW { lpfnWndProc: Some(frame_proc), lpszClassName: w!("AetherFrames"), ..Default::default() };
            RegisterClassW(&class); // the second thread finds it registered
            h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("AetherFrames"), w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).unwrap_or_default();
        }
        if h.0.is_null() {
            return false;
        }
        FRAME_WND.with(|w| w.set(h.0 as isize));
    }
    FRAME_FNS.with(|v| {
        let mut v = v.borrow_mut();
        if !v.iter().any(|x| std::ptr::fn_addr_eq(*x, f)) {
            v.push(f);
        }
    });
    beat(h, FRAME_ID);
    true
}

unsafe extern "system" fn frame_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> windows::Win32::Foundation::LRESULT {
    if m == WM_TIMER && wp.0 == FRAME_ID {
        if beat_taken(h, FRAME_ID) {
            // Nothing is borrowed while they run: one may start another.
            let now = FRAME_FNS.with(|v| std::mem::take(&mut *v.borrow_mut()));
            let on: Vec<fn() -> bool> = now.into_iter().filter(|f| f()).collect();
            let empty = FRAME_FNS.with(|v| {
                let mut v = v.borrow_mut();
                for f in on {
                    if !v.iter().any(|x| std::ptr::fn_addr_eq(*x, f)) {
                        v.push(f);
                    }
                }
                v.is_empty()
            });
            if empty {
                beat_end(h, FRAME_ID);
            }
        }
        return windows::Win32::Foundation::LRESULT(0);
    }
    // SAFETY: only passes the message on.
    unsafe { windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(h, m, wp, lp) }
}
