//! Native Night Light engine & Settings window for AetherRS.
//!
//! Replaces the broken Windows CloudStore registry byte-flip (which does not work on modern
//! Windows 11 or when explorer.exe is off) with a real multi-monitor color temperature engine:
//! - Primary: per-monitor `SetDeviceGammaRamp` (instant, zero CPU, works across all monitors)
//! - Automatic fallback: Windows Magnification API (`MagSetFullscreenColorEffect`) when a GPU
//!   driver blocks gamma ramps.
//! - Persistent configuration in `settings.ini` (`[nightlight]`) with optional automatic schedule.
//! - Native DPI-aware (1280..8K) Win11 Mica Settings window with live strength/Kelvin slider,
//!   On/Off switch, and schedule hour steppers.

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateDCW, DeleteDC, EndPaint, EnumDisplayMonitors, GetMonitorInfoW, InvalidateRect,
    MonitorFromPoint, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::Magnification::{MagInitialize, MagSetFullscreenColorEffect, MAGCOLOREFFECT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetCursorPos, GetSystemMetrics, IsIconic,
    IsWindow, LoadCursorW, RegisterClassExW, SetForegroundWindow, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW,
    IDC_ARROW, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE, SWP_NOZORDER, SW_RESTORE, SW_SHOW, WINDOW_EX_STYLE,
    WM_CLOSE, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY, WM_PAINT,
    WNDCLASSEXW, WS_CLIPCHILDREN, WS_POPUP,
};

use crate::app_frame::{adaptive_accent, apply_frame, want_dark};
use aether_core::canvas::{Canvas, Color, Font, Rect};
use crate::sync::SyncCell;
use crate::wide::{pcw, to_wide_z};

const DLG_CLASS: &str = "AetherRSNightLightDlg";

#[derive(Clone, Copy, Debug)]
struct NlConfig {
    enabled: bool,
    /// 0..=100 (0 = 6500K neutral daylight, 100 = 1500K deep warm amber).
    strength: i32,
    schedule: bool,
    start_hour: i32,
    end_hour: i32,
    /// Last schedule window state so manual toggles aren't immediately overridden.
    last_in_window: Option<bool>,
    /// Pause warm color tint while color-critical design/print apps are in the foreground.
    pause_design: bool,
}

impl Default for NlConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            strength: 48,
            schedule: false,
            start_hour: 21,
            end_hour: 7,
            last_in_window: None,
            pause_design: true,
        }
    }
}

static CFG: SyncCell<RefCell<NlConfig>> = SyncCell::new(RefCell::new(NlConfig {
    enabled: false,
    strength: 48,
    schedule: false,
    start_hour: 21,
    end_hour: 7,
    last_in_window: None,
    pause_design: true,
}));

const DEFAULT_DESIGN_APPS: &[&str] = &[
    "coreldrw.exe",
    "illustrator.exe",
    "photoshop.exe",
    "indesign.exe",
    "designer.exe",
    "photo.exe",
    "affinitydesigner2.exe",
    "affinityphoto2.exe",
    "affinitypublisher2.exe",
    "inkscape.exe",
    "krita.exe",
    "gimp-2.10.exe",
    "gimp-3.exe",
    "lightroom.exe",
    "captureone.exe",
    "davinciresolve.exe",
];

static PAUSED_FOR_APP: SyncCell<RefCell<Option<String>>> = SyncCell::new(RefCell::new(None));
static PAUSE_LIST: SyncCell<RefCell<Vec<String>>> = SyncCell::new(RefCell::new(Vec::new()));

static MAG_ACTIVE: AtomicBool = AtomicBool::new(false);
static MAG_INIT: AtomicBool = AtomicBool::new(false);

/// Map strength (0..=100) to color temperature in Kelvin (6500K..=1500K).
pub fn strength_to_kelvin(strength: i32) -> i32 {
    let s = strength.clamp(0, 100);
    6500 - s * 50
}

/// Planckian locus RGB multipliers (Tanner Helland approximation) in `(0.0..=1.0]`.
fn kelvin_rgb(kelvin: i32) -> (f32, f32, f32) {
    let k = kelvin.clamp(1500, 6500) as f64;
    if k >= 6480.0 {
        return (1.0, 1.0, 1.0);
    }
    let temp = k / 100.0;
    let r = 1.0f64;
    let g = (99.4708025861 * temp.ln() - 161.1195681661).clamp(60.0, 255.0) / 255.0;
    let b = if temp <= 19.0 {
        46.0 / 255.0
    } else {
        (138.5177312231 * (temp - 10.0).ln() - 305.0447927307).clamp(46.0, 255.0) / 255.0
    };
    (r as f32, g as f32, b as f32)
}

#[link(name = "gdi32")]
extern "system" {
    fn SetDeviceGammaRamp(hdc: *mut c_void, lp_ramp: *const c_void) -> i32;
}

struct RampApplyCtx {
    ramp: [[u16; 256]; 3],
    ok_count: i32,
    fail_count: i32,
}

unsafe extern "system" fn mon_enum_cb(hmon: HMONITOR, _hdc: HDC, _rc: *mut RECT, data: LPARAM) -> BOOL {
    let ctx = &mut *(data.0 as *mut RampApplyCtx);
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(hmon, &mut mi.monitorInfo as *mut MONITORINFO).as_bool() {
        let dc = CreateDCW(PCWSTR::null(), PCWSTR(mi.szDevice.as_ptr()), PCWSTR::null(), None);
        if !dc.0.is_null() {
            let ok = SetDeviceGammaRamp(dc.0, ctx.ramp.as_ptr() as *const c_void) != 0;
            let _ = DeleteDC(dc);
            if ok {
                ctx.ok_count += 1;
            } else {
                ctx.fail_count += 1;
            }
        }
    }
    BOOL(1)
}

fn apply_mag_fallback(r: f32, g: f32, b: f32, active: bool) {
    unsafe {
        if !active && !MAG_ACTIVE.load(Ordering::Relaxed) {
            return;
        }
        if !MAG_INIT.load(Ordering::Relaxed) {
            if MagInitialize().as_bool() {
                MAG_INIT.store(true, Ordering::Relaxed);
            } else {
                return;
            }
        }
        let eff = MAGCOLOREFFECT {
            transform: [
                r, 0.0, 0.0, 0.0, 0.0,
                0.0, g, 0.0, 0.0, 0.0,
                0.0, 0.0, b, 0.0, 0.0,
                0.0, 0.0, 0.0, 1.0, 0.0,
                0.0, 0.0, 0.0, 0.0, 1.0,
            ],
        };
        let _ = MagSetFullscreenColorEffect(&eff);
        MAG_ACTIVE.store(active, Ordering::Relaxed);
    }
}

/// The tint that is on the screens now, and the change that is allowed to go on.
static SHOWN: std::sync::Mutex<(f32, f32, f32)> = std::sync::Mutex::new((1.0, 1.0, 1.0));
static CHANGE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn wanted(enabled: bool, strength: i32) -> (f32, f32, f32) {
    if enabled { kelvin_rgb(strength_to_kelvin(strength)) } else { (1.0, 1.0, 1.0) }
}

/// At once: while a slider is dragged, and after something else has reset the screens.
fn apply_hardware(enabled: bool, strength: i32) {
    let turn = CHANGE.fetch_add(1, Ordering::SeqCst) + 1;
    put_tint(wanted(enabled, strength), turn);
}

/// Over half a second, so the eyes can follow. A newer change ends an older one where it is.
fn fade_hardware(enabled: bool, strength: i32) {
    let to = wanted(enabled, strength);
    let turn = CHANGE.fetch_add(1, Ordering::SeqCst) + 1;
    let ms = aether_core::anim::scale_ms(500.0);
    if ms <= 0.0 {
        return put_tint(to, turn);
    }
    let started = std::thread::Builder::new().name("nightlight".into()).stack_size(128 * 1024).spawn(move || {
        let from = *SHOWN.lock().unwrap_or_else(|e| e.into_inner());
        let t0 = std::time::Instant::now();
        loop {
            let p = (t0.elapsed().as_secs_f32() * 1000.0 / ms).min(1.0);
            let e = p * p * (3.0 - 2.0 * p);
            let mix = |a: f32, b: f32| a + (b - a) * e;
            put_tint((mix(from.0, to.0), mix(from.1, to.1), mix(from.2, to.2)), turn);
            if p >= 1.0 || CHANGE.load(Ordering::SeqCst) != turn {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
    });
    if started.is_err() {
        put_tint(to, turn);
    }
}

/// After the screens have changed or the PC woke up: drivers forget the tint.
pub fn reapply() {
    let c = *CFG.borrow();
    if c.enabled && PAUSED_FOR_APP.borrow().is_none() {
        apply_hardware(true, c.strength);
    }
}

/// Reload `[nightlight]` design-app auto-pause settings when Settings updates `settings.ini`.
pub fn reload_design_pause() {
    let pause_design = super::core_c1::ini_int("nightlight", "pausedesign", 1) != 0;
    let custom = crate::ini::IniStore::new().get("nightlight", "pauseapps").unwrap_or_default();
    let mut list: Vec<String> = DEFAULT_DESIGN_APPS.iter().map(|s| s.to_string()).collect();
    for item in custom.split(',').map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()) {
        if !list.iter().any(|x| x == &item) {
            list.push(item);
        }
    }
    *PAUSE_LIST.borrow_mut() = list;
    CFG.borrow_mut().pause_design = pause_design;
    if !pause_design && PAUSED_FOR_APP.borrow_mut().take().is_some() {
        let c = *CFG.borrow();
        if c.enabled {
            fade_hardware(true, c.strength);
        }
        refresh_settings_window();
    }
}

/// Automatically pause Night Light when a color-critical design or print app is in the foreground,
/// restoring true ICC/monitor color accuracy immediately and resuming once the user switches away.
pub fn on_foreground_exe(exe_name: &str) {
    let c = *CFG.borrow();
    if !c.enabled || !c.pause_design {
        if PAUSED_FOR_APP.borrow_mut().take().is_some() && c.enabled {
            fade_hardware(true, c.strength);
            refresh_settings_window();
        }
        return;
    }
    let low = exe_name.trim().to_ascii_lowercase();
    let matched = !low.is_empty() && {
        let list = PAUSE_LIST.borrow();
        if list.is_empty() {
            DEFAULT_DESIGN_APPS.iter().any(|a| *a == low)
        } else {
            list.iter().any(|a| a == &low)
        }
    };
    let prev = PAUSED_FOR_APP.borrow().clone();
    if matched {
        if prev.as_deref() != Some(exe_name) {
            *PAUSED_FOR_APP.borrow_mut() = Some(exe_name.to_string());
            apply_hardware(false, c.strength);
            refresh_settings_window();
        }
    } else if prev.is_some() {
        *PAUSED_FOR_APP.borrow_mut() = None;
        fade_hardware(true, c.strength);
        refresh_settings_window();
    }
}

fn put_tint((r, g, b): (f32, f32, f32), turn: u32) {
    // One at a time; what is out of date by now is left out.
    let mut shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    if CHANGE.load(Ordering::SeqCst) != turn {
        return;
    }
    *shown = (r, g, b);
    let enabled = (r, g, b) != (1.0, 1.0, 1.0);
    let mut ramp = [[0u16; 256]; 3];
    for i in 0..256 {
        let base = (i as f32) * 256.0;
        ramp[0][i] = (base * r).round().clamp(0.0, 65535.0) as u16;
        ramp[1][i] = (base * g).round().clamp(0.0, 65535.0) as u16;
        ramp[2][i] = (base * b).round().clamp(0.0, 65535.0) as u16;
    }
    let mut ctx = RampApplyCtx { ramp, ok_count: 0, fail_count: 0 };
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(mon_enum_cb), LPARAM(&mut ctx as *mut RampApplyCtx as isize));
    }
    if ctx.ok_count > 0 && ctx.fail_count == 0 {
        // Gamma ramp succeeded cleanly on all monitors; clear any prior magnification fallback.
        if MAG_ACTIVE.load(Ordering::Relaxed) {
            apply_mag_fallback(1.0, 1.0, 1.0, false);
        }
    } else {
        // Fallback for GPU/HDR drivers that block SetDeviceGammaRamp.
        apply_mag_fallback(r, g, b, enabled);
    }
}

fn load_cfg() -> NlConfig {
    let enabled = super::core_c1::ini_int("nightlight", "enabled", 0) != 0;
    let strength = super::core_c1::ini_int("nightlight", "strength", 48).clamp(0, 100);
    let schedule = super::core_c1::ini_int("nightlight", "schedule", 0) != 0;
    let start_hour = super::core_c1::ini_int("nightlight", "start_hour", 21).clamp(0, 23);
    let end_hour = super::core_c1::ini_int("nightlight", "end_hour", 7).clamp(0, 23);
    let pause_design = super::core_c1::ini_int("nightlight", "pausedesign", 1) != 0;
    NlConfig { enabled, strength, schedule, start_hour, end_hour, last_in_window: None, pause_design }
}

fn save_cfg(c: NlConfig) {
    let st = crate::ini::IniStore::new();
    let _ = st.set("nightlight", "enabled", if c.enabled { "1" } else { "0" });
    let _ = st.set("nightlight", "strength", &c.strength.to_string());
    let _ = st.set("nightlight", "schedule", if c.schedule { "1" } else { "0" });
    let _ = st.set("nightlight", "start_hour", &c.start_hour.to_string());
    let _ = st.set("nightlight", "end_hour", &c.end_hour.to_string());
    let _ = st.set("nightlight", "pausedesign", if c.pause_design { "1" } else { "0" });
}

fn in_schedule_window(start_h: i32, end_h: i32) -> bool {
    let lt = unsafe { GetLocalTime() };
    let h = lt.wHour as i32;
    if start_h == end_h {
        return false;
    }
    if start_h < end_h {
        h >= start_h && h < end_h
    } else {
        h >= start_h || h < end_h
    }
}

// ---------------------------------------------------------------- Windows' own night light
// Windows keeps whether its night light is on in a small record. Two of them would tint the screen twice and each would say
// something else, so there is one state: when it is switched on in Windows' Settings, this one takes it over.

const WIN_STATE: &str = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate";
const REC_HEAD: [u8; 10] = [0x43, 0x42, 0x01, 0x00, 0x0A, 0x02, 0x01, 0x00, 0x2A, 0x06];
const REC_MARK: [u8; 4] = [0x43, 0x42, 0x01, 0x00];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WinNight {
    On,
    Off,
    /// The length in the record does not fit what is in it. An early AetherRS version wrote such records.
    Broken,
}

/// Reads the record; `None` = it has a form that is not known here and is left alone.
pub fn win_night(d: &[u8]) -> Option<WinNight> {
    if d.len() < 24 || d[..10] != REC_HEAD || d[15..18] != [0x2A, 0x2B, 0x0E] || d[19..23] != REC_MARK {
        return None;
    }
    let on = d.get(23..25) == Some(&[0x10, 0x00]);
    if d.len() != 19 + d[18] as usize + 3 {
        return Some(WinNight::Broken);
    }
    Some(if on { WinNight::On } else { WinNight::Off })
}

/// The same record switched off, with the time of the change (seconds since 1970).
pub fn win_night_off(d: &[u8], now: u32) -> Option<Vec<u8>> {
    let was = win_night(d)?;
    if was == WinNight::Off {
        return None;
    }
    let on = d.get(23..25) == Some(&[0x10, 0x00]);
    let end = d.len() - 3;
    let mut inner = REC_MARK.to_vec();
    inner.extend_from_slice(&d[if on { 25 } else { 23 }..end]);
    let mut out = REC_HEAD.to_vec();
    let mut t = now;
    for i in 0..5 {
        out.push((t & 0x7F) as u8 | if i < 4 { 0x80 } else { 0 });
        t >>= 7;
    }
    out.extend_from_slice(&[0x2A, 0x2B, 0x0E, u8::try_from(inner.len()).ok()?]);
    out.extend_from_slice(&inner);
    out.extend_from_slice(&[0, 0, 0]);
    Some(out)
}

/// Take over Windows' night light if it was switched on there.
pub fn follow_windows() {
    let Some(d) = crate::reg::get_binary(WIN_STATE, "Data") else { return };
    let was = win_night(&d);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs() as u32);
    let Some(off) = win_night_off(&d, now) else { return };
    if !crate::reg::set_binary(WIN_STATE, "Data", &off) {
        return;
    }
    crate::log::log(&format!("night light: Windows' own was {was:?}; AetherRS looks after it now"));
    if was == Some(WinNight::On) && !is_on() {
        set_enabled(true);
    }
}

/// On a schedule, from, to (hours).
pub fn schedule() -> (bool, i32, i32) {
    let c = CFG.borrow();
    (c.schedule, c.start_hour, c.end_hour)
}

/// Switch the schedule or move its hours. What it says for now is applied at once.
pub fn set_schedule(on: bool, start: i32, end: i32) {
    {
        let mut c = CFG.borrow_mut();
        (c.schedule, c.start_hour, c.end_hour) = (on, start.rem_euclid(24), end.rem_euclid(24));
        c.last_in_window = None;
        save_cfg(*c);
    }
    tick_schedule();
    refresh_settings_window();
}

/// Initialize Night Light on shell startup and apply saved/scheduled state.
pub fn init() {
    let mut c = load_cfg();
    if c.schedule {
        let inside = in_schedule_window(c.start_hour, c.end_hour);
        c.last_in_window = Some(inside);
        if inside {
            c.enabled = true;
        }
    }
    *CFG.borrow_mut() = c;
    reload_design_pause();
    if c.enabled {
        apply_hardware(true, c.strength);
    }
    follow_windows();
}

/// Periodic schedule check (called from the shell's clock/minute timer).
pub fn tick_schedule() {
    follow_windows();
    let mut apply = None;
    {
        let mut c = CFG.borrow_mut();
        if !c.schedule {
            c.last_in_window = None;
            return;
        }
        let inside = in_schedule_window(c.start_hour, c.end_hour);
        if c.last_in_window != Some(inside) {
            c.last_in_window = Some(inside);
            if c.enabled != inside {
                c.enabled = inside;
                save_cfg(*c);
                apply = Some((c.enabled, c.strength));
            }
        }
    }
    if let Some((en, strn)) = apply {
        fade_hardware(en, strn);
        refresh_settings_window();
    }
}

pub fn is_on() -> bool {
    CFG.borrow().enabled
}

/// The chosen warmth, also while it is off.
pub fn chosen_kelvin() -> i32 {
    strength_to_kelvin(CFG.borrow().strength)
}

pub fn current_kelvin() -> i32 {
    let c = *CFG.borrow();
    if c.enabled { strength_to_kelvin(c.strength) } else { 6500 }
}

pub fn set_kelvin(k: u32) {
    let k = (k as i32).clamp(1500, 6500);
    let s = ((6500 - k) / 50).clamp(0, 100);
    set_strength(s, true);
    refresh_settings_window();
}

pub fn toggle() -> bool {
    let c = {
        let mut g = CFG.borrow_mut();
        g.enabled = !g.enabled;
        save_cfg(*g);
        *g
    };
    fade_hardware(c.enabled, c.strength);
    refresh_settings_window();
    c.enabled
}

fn set_enabled(on: bool) {
    let c = {
        let mut g = CFG.borrow_mut();
        g.enabled = on;
        save_cfg(*g);
        *g
    };
    fade_hardware(c.enabled, c.strength);
}

fn set_strength(s: i32, persist: bool) {
    let c = {
        let mut g = CFG.borrow_mut();
        g.strength = s.clamp(0, 100);
        if !g.enabled {
            g.enabled = true;
        }
        if persist {
            save_cfg(*g);
        }
        *g
    };
    apply_hardware(c.enabled, c.strength);
}

// ============================================================================
// Native Night Light Settings Window (Mica, DPI-aware 1280..8K)
// ============================================================================

struct DlgState {
    hwnd: HWND,
    w: f32,
    h: f32,
    scale: f32,
    dark: bool,
    accent: Color,
    hover: i32, // 0 none, 1 close, 2 toggle, 3 slider, 4 sched toggle, 5 start-, 6 start+, 7 end-, 8 end+, 9 reset, 10 done
    dragging_slider: bool,
    tracking: bool,
}

static DLG: SyncCell<RefCell<Option<DlgState>>> = SyncCell::new(RefCell::new(None));

fn c_rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn refresh_settings_window() {
    let h = DLG.borrow().as_ref().map(|s| s.hwnd).unwrap_or_default();
    if !h.0.is_null() && unsafe { IsWindow(Some(h)) }.as_bool() {
        let _ = unsafe { InvalidateRect(Some(h), None, false) };
    }
}

impl DlgState {
    fn close_rc(&self) -> Rect { Rect { left: self.w - 40.0, top: 14.0, right: self.w - 14.0, bottom: 40.0 } }
    fn toggle_rc(&self) -> Rect { Rect { left: self.w - 72.0, top: 88.0, right: self.w - 28.0, bottom: 112.0 } }
    fn slider_rc(&self) -> Rect { Rect { left: 32.0, top: 184.0, right: self.w - 32.0, bottom: 208.0 } }
    fn sched_rc(&self) -> Rect { Rect { left: self.w - 72.0, top: 244.0, right: self.w - 28.0, bottom: 268.0 } }
    fn design_rc(&self) -> Rect {
        let top = if CFG.borrow().schedule { 338.0 } else { 300.0 };
        Rect { left: self.w - 72.0, top, right: self.w - 28.0, bottom: top + 24.0 }
    }
    fn start_minus_rc(&self) -> Rect { Rect { left: 100.0, top: 282.0, right: 124.0, bottom: 306.0 } }
    fn start_plus_rc(&self) -> Rect { Rect { left: 178.0, top: 282.0, right: 202.0, bottom: 306.0 } }
    fn end_minus_rc(&self) -> Rect { Rect { left: self.w - 134.0, top: 282.0, right: self.w - 110.0, bottom: 306.0 } }
    fn end_plus_rc(&self) -> Rect { Rect { left: self.w - 56.0, top: 282.0, right: self.w - 32.0, bottom: 306.0 } }
    fn reset_rc(&self) -> Rect { Rect { left: 20.0, top: self.h - 52.0, right: 120.0, bottom: self.h - 18.0 } }
    fn done_rc(&self) -> Rect { Rect { left: self.w - 120.0, top: self.h - 52.0, right: self.w - 20.0, bottom: self.h - 18.0 } }

    fn hit(&self, x: f32, y: f32) -> i32 {
        let inside = |r: Rect| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
        if inside(self.close_rc()) { return 1; }
        if inside(self.toggle_rc()) { return 2; }
        if inside(self.slider_rc()) { return 3; }
        if inside(self.sched_rc()) { return 4; }
        if inside(self.design_rc()) { return 11; }
        if CFG.borrow().schedule {
            if inside(self.start_minus_rc()) { return 5; }
            if inside(self.start_plus_rc()) { return 6; }
            if inside(self.end_minus_rc()) { return 7; }
            if inside(self.end_plus_rc()) { return 8; }
        }
        if inside(self.reset_rc()) { return 9; }
        if inside(self.done_rc()) { return 10; }
        0
    }

    fn slider_val_from_x(&self, x: f32) -> i32 {
        let r = self.slider_rc();
        let t = ((x - r.left) / (r.right - r.left).max(1.0)).clamp(0.0, 1.0);
        (t * 100.0).round() as i32
    }

    fn paint(&self, hdc: HDC) {
        let pw = (self.w * self.scale).round() as i32;
        let ph = (self.h * self.scale).round() as i32;
        let Some(c) = Canvas::new(pw, ph, self.scale) else { return };
        c.set_mica(true);
        c.clear_transparent();

        let dark = self.dark;
        let bg = Color { a: 0.96, ..aether_core::canvas::tint(dark, 0.05) };
        let card = if dark { c_rgba(255, 255, 255, 0.05) } else { c_rgba(255, 255, 255, 0.88) };
        let btn_bg = if dark { c_rgba(255, 255, 255, 0.08) } else { c_rgba(15, 23, 42, 0.06) };
        let btn_hot = if dark { c_rgba(255, 255, 255, 0.14) } else { c_rgba(15, 23, 42, 0.11) };
        let border = if dark { c_rgba(255, 255, 255, 0.10) } else { c_rgba(15, 23, 42, 0.10) };
        let text = if dark { c_rgba(248, 250, 252, 1.0) } else { c_rgba(18, 22, 28, 1.0) };
        let sub = if dark { c_rgba(166, 174, 188, 1.0) } else { c_rgba(92, 102, 118, 1.0) };
        let acc = self.accent;
        let warm = c_rgba(245, 166, 66, 1.0);

        c.fill(Rect { left: 0.0, top: 0.0, right: self.w, bottom: self.h }, 0.0, bg);

        let f_title = Font::new("Segoe UI Variable Display", 17.5, 600, false, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);
        let f_lbl = Font::new("Segoe UI Variable Text", 13.5, 600, false, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 12.5, 600, true, self.scale);
        let f_ico = Font::new("Segoe Fluent Icons", 15.0, 400, true, self.scale);
        let f_ico_lg = Font::new("Segoe Fluent Icons", 20.0, 400, true, self.scale);

        let cfg = *CFG.borrow();
        let kelvin = strength_to_kelvin(cfg.strength);

        // Header
        let badge = Rect { left: 20.0, top: 16.0, right: 56.0, bottom: 52.0 };
        c.fill(badge, 10.0, if cfg.enabled { c_rgba(245, 166, 66, 0.22) } else { card });
        c.stroke(badge, 10.0, if cfg.enabled { c_rgba(245, 166, 66, 0.55) } else { border }, 1.0);
        c.text("\u{E708}", &f_ico_lg, badge, if cfg.enabled { warm } else { sub });
        c.text("Night light", &f_title, Rect { left: 68.0, top: 15.0, right: self.w - 48.0, bottom: 38.0 }, text);
        c.text("Display warmer colors to help reduce eye strain", &f_sub, Rect { left: 68.0, top: 38.0, right: self.w - 48.0, bottom: 55.0 }, sub);

        let cr = self.close_rc();
        if self.hover == 1 {
            c.fill(cr, 6.0, btn_hot);
        }
        c.text("\u{E8BB}", &f_ico, cr, if self.hover == 1 { text } else { sub });

        // Card 1: On / Off Toggle
        let c1 = Rect { left: 20.0, top: 70.0, right: self.w - 20.0, bottom: 130.0 };
        c.fill(c1, 10.0, card);
        c.stroke(c1, 10.0, border, 1.0);
        c.text("Turn on now", &f_lbl, Rect { left: 34.0, top: 80.0, right: self.w - 90.0, bottom: 100.0 }, text);
        let paused_app = PAUSED_FOR_APP.borrow().clone();
        let st_txt = if let Some(app) = paused_app {
            format!("Paused for {app} (accurate colors)")
        } else if cfg.enabled {
            format!("Active \u{00B7} {}K warm tint (alters screen colors)", kelvin)
        } else {
            "Off \u{00B7} 6500K standard daylight".to_string()
        };
        c.text(&st_txt, &f_sub, Rect { left: 34.0, top: 101.0, right: self.w - 90.0, bottom: 120.0 }, sub);
        draw_switch(&c, self.toggle_rc(), cfg.enabled, warm, border, dark);

        // Card 2: Strength / Color Temperature Slider
        let c2 = Rect { left: 20.0, top: 142.0, right: self.w - 20.0, bottom: 222.0 };
        c.fill(c2, 10.0, card);
        c.stroke(c2, 10.0, border, 1.0);
        c.text("Strength", &f_lbl, Rect { left: 34.0, top: 152.0, right: 160.0, bottom: 174.0 }, text);
        let val_txt = format!("{}% \u{00B7} {}K", cfg.strength, kelvin);
        c.text(&val_txt, &f_sub, Rect { left: self.w - 140.0, top: 154.0, right: self.w - 32.0, bottom: 174.0 }, if cfg.enabled { warm } else { sub });

        let sr = self.slider_rc();
        let track_y = (sr.top + sr.bottom) * 0.5;
        let track = Rect { left: sr.left, top: track_y - 3.5, right: sr.right, bottom: track_y + 3.5 };
        c.fill(track, 3.5, if dark { c_rgba(255, 255, 255, 0.14) } else { c_rgba(15, 23, 42, 0.14) });
        let t = (cfg.strength as f32 / 100.0).clamp(0.0, 1.0);
        let thumb_x = sr.left + (sr.right - sr.left) * t;
        c.fill(Rect { left: sr.left, top: track.top, right: thumb_x.max(sr.left + 6.0), bottom: track.bottom }, 3.5, warm);
        let knob = Rect { left: thumb_x - 9.0, top: track_y - 9.0, right: thumb_x + 9.0, bottom: track_y + 9.0 };
        c.fill(knob, 9.0, c_rgba(255, 255, 255, 1.0));
        c.stroke(knob, 9.0, warm, 2.0);

        // Card 3: Schedule
        let c3 = Rect { left: 20.0, top: 234.0, right: self.w - 20.0, bottom: if cfg.schedule { 320.0 } else { 282.0 } };
        c.fill(c3, 10.0, card);
        c.stroke(c3, 10.0, border, 1.0);
        c.text("Schedule night light", &f_lbl, Rect { left: 34.0, top: 244.0, right: self.w - 90.0, bottom: 268.0 }, text);
        draw_switch(&c, self.sched_rc(), cfg.schedule, acc, border, dark);

        if cfg.schedule {
            c.text("Turn on", &f_sub, Rect { left: 34.0, top: 285.0, right: 96.0, bottom: 304.0 }, sub);
            draw_stepper(&c, self.start_minus_rc(), "-", self.hover == 5, btn_bg, btn_hot, text, &f_btn);
            let s_lbl = format!("{:02}:00", cfg.start_hour);
            c.text(&s_lbl, &f_btn, Rect { left: 126.0, top: 282.0, right: 176.0, bottom: 306.0 }, text);
            draw_stepper(&c, self.start_plus_rc(), "+", self.hover == 6, btn_bg, btn_hot, text, &f_btn);

            c.text("Off", &f_sub, Rect { left: self.w - 166.0, top: 285.0, right: self.w - 136.0, bottom: 304.0 }, sub);
            draw_stepper(&c, self.end_minus_rc(), "-", self.hover == 7, btn_bg, btn_hot, text, &f_btn);
            let e_lbl = format!("{:02}:00", cfg.end_hour);
            c.text(&e_lbl, &f_btn, Rect { left: self.w - 108.0, top: 282.0, right: self.w - 58.0, bottom: 306.0 }, text);
            draw_stepper(&c, self.end_plus_rc(), "+", self.hover == 8, btn_bg, btn_hot, text, &f_btn);
        }

        // Card 4: Color accuracy notice & auto-pause for design/print apps
        let c4_top = if cfg.schedule { 328.0 } else { 290.0 };
        let c4 = Rect { left: 20.0, top: c4_top, right: self.w - 20.0, bottom: c4_top + 52.0 };
        c.fill(c4, 10.0, card);
        c.stroke(c4, 10.0, border, 1.0);
        c.text("Pause for design & print apps", &f_lbl, Rect { left: 34.0, top: c4_top + 7.0, right: self.w - 86.0, bottom: c4_top + 26.0 }, text);
        c.text("Night light alters screen colors; auto-pause keeps print colors true", &f_sub, Rect { left: 34.0, top: c4_top + 27.0, right: self.w - 86.0, bottom: c4_top + 46.0 }, sub);
        draw_switch(&c, self.design_rc(), cfg.pause_design, acc, border, dark);

        // Footer buttons
        let rr = self.reset_rc();
        c.fill(rr, 7.0, if self.hover == 9 { btn_hot } else { btn_bg });
        c.stroke(rr, 7.0, border, 1.0);
        c.text("Reset", &f_btn, rr, text);

        let dr = self.done_rc();
        c.fill(dr, 7.0, if self.hover == 10 { c_rgba((acc.r * 225.0) as u8, (acc.g * 225.0) as u8, (acc.b * 225.0) as u8, 1.0) } else { acc });
        c.text("Done", &f_btn, dr, c_rgba(255, 255, 255, 1.0));

        c.blit(hdc);
    }
}

fn draw_switch(c: &Canvas, r: Rect, on: bool, on_col: Color, border: Color, dark: bool) {
    let rad = (r.bottom - r.top) * 0.5;
    if on {
        c.fill(r, rad, on_col);
    } else {
        c.fill(r, rad, if dark { c_rgba(255, 255, 255, 0.12) } else { c_rgba(15, 23, 42, 0.12) });
        c.stroke(r, rad, border, 1.0);
    }
    let kd = (r.bottom - r.top) - 6.0;
    let kx = if on { r.right - kd - 3.0 } else { r.left + 3.0 };
    c.fill(Rect { left: kx, top: r.top + 3.0, right: kx + kd, bottom: r.top + 3.0 + kd }, kd * 0.5, c_rgba(255, 255, 255, 1.0));
}

fn draw_stepper(c: &Canvas, r: Rect, lbl: &str, hot: bool, bg: Color, bg_hot: Color, fg: Color, f: &Font) {
    c.fill(r, 5.0, if hot { bg_hot } else { bg });
    c.text(lbl, f, r, fg);
}

unsafe extern "system" fn dlg_wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        0x02E0 /* WM_DPICHANGED */ => {
            let dpi = ((wp.0 & 0xFFFF) as u32).max(96);
            let scale = dpi as f32 / 96.0;
            if lp.0 != 0 {
                let rc = *(lp.0 as *const RECT);
                let _ = SetWindowPos(h, None, rc.left, rc.top, (rc.right - rc.left).max(320), (rc.bottom - rc.top).max(300), SWP_NOZORDER | SWP_NOACTIVATE);
            }
            if let Some(st) = DLG.borrow_mut().as_mut() {
                st.scale = scale;
                let mut rc = RECT::default();
                if GetClientRect(h, &mut rc).is_ok() {
                    st.w = (rc.right - rc.left).max(320) as f32 / scale;
                    st.h = (rc.bottom - rc.top).max(300) as f32 / scale;
                }
            }
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = windows::Win32::Graphics::Gdi::PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            if let Some(st) = DLG.borrow().as_ref() {
                st.paint(hdc);
            }
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let mut drag_val = None;
            let mut changed = false;
            if let Some(st) = DLG.borrow_mut().as_mut() {
                let (x, y) = (px / st.scale, py / st.scale);
                if st.dragging_slider {
                    drag_val = Some(st.slider_val_from_x(x));
                    changed = true;
                } else {
                    if !st.tracking {
                        st.tracking = true;
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                    }
                    let nh = st.hit(x, y);
                    if nh != st.hover {
                        st.hover = nh;
                        changed = true;
                    }
                }
            }
            if let Some(v) = drag_val {
                set_strength(v, false);
            }
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            if let Some(st) = DLG.borrow_mut().as_mut() {
                st.tracking = false;
                if st.hover != 0 {
                    st.hover = 0;
                    let _ = InvalidateRect(Some(h), None, false);
                }
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let mut was_drag = false;
            if let Some(st) = DLG.borrow_mut().as_mut() {
                if st.dragging_slider {
                    st.dragging_slider = false;
                    was_drag = true;
                }
            }
            if was_drag {
                if GetCapture() == h {
                    let _ = ReleaseCapture();
                }
                let c = *CFG.borrow();
                save_cfg(c);
                let _ = InvalidateRect(Some(h), None, false);
                return LRESULT(0);
            }
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let (hit, slider_v) = {
                let mut g = DLG.borrow_mut();
                if let Some(st) = g.as_mut() {
                    let (x, y) = (px / st.scale, py / st.scale);
                    let id = st.hit(x, y);
                    if id == 3 {
                        st.dragging_slider = true;
                        (3, Some(st.slider_val_from_x(x)))
                    } else {
                        (id, None)
                    }
                } else {
                    (0, None)
                }
            };
            match hit {
                1 | 10 => {
                    let _ = DestroyWindow(h);
                    return LRESULT(0);
                }
                2 => {
                    let on = !is_on();
                    set_enabled(on);
                }
                3 => {
                    let _ = SetCapture(h);
                    if let Some(v) = slider_v {
                        set_strength(v, true);
                    }
                }
                4 => {
                    let mut c = CFG.borrow_mut();
                    c.schedule = !c.schedule;
                    c.last_in_window = None;
                    save_cfg(*c);
                    drop(c);
                    tick_schedule();
                }
                5..=8 => {
                    let mut c = CFG.borrow_mut();
                    match hit {
                        5 => c.start_hour = (c.start_hour + 23) % 24,
                        6 => c.start_hour = (c.start_hour + 1) % 24,
                        7 => c.end_hour = (c.end_hour + 23) % 24,
                        8 => c.end_hour = (c.end_hour + 1) % 24,
                        _ => {}
                    }
                    c.last_in_window = None;
                    save_cfg(*c);
                    drop(c);
                    tick_schedule();
                }
                9 => {
                    let def = NlConfig::default();
                    *CFG.borrow_mut() = def;
                    save_cfg(def);
                    apply_hardware(false, def.strength);
                }
                11 => {
                    let mut c = CFG.borrow_mut();
                    c.pause_design = !c.pause_design;
                    save_cfg(*c);
                    let on = c.pause_design;
                    let enabled = c.enabled;
                    let strength = c.strength;
                    drop(c);
                    if !on && PAUSED_FOR_APP.borrow_mut().take().is_some() && enabled {
                        fade_hardware(true, strength);
                    }
                }
                _ => {}
            }
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            if wp.0 == 0x1B /* VK_ESCAPE */ {
                let _ = DestroyWindow(h);
                return LRESULT(0);
            }
        }
        WM_CLOSE => {
            let _ = DestroyWindow(h);
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            *DLG.borrow_mut() = None;
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

/// Open (or focus) the native Night Light settings window.
pub fn open_settings() {
    // On its own line: restoring the window sends it WM_SIZE, which changes `DLG`.
    let open = DLG.borrow().as_ref().map(|s| s.hwnd);
    if let Some(existing) = open {
        if !existing.0.is_null() && unsafe { IsWindow(Some(existing)) }.as_bool() {
            unsafe {
                if IsIconic(existing).as_bool() {
                    let _ = ShowWindow(existing, SW_RESTORE);
                }
                let _ = SetForegroundWindow(existing);
                let _ = InvalidateRect(Some(existing), None, false);
            }
            return;
        }
    }

    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(DLG_CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(dlg_wnd_proc),
        hInstance: inst.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls_w),
        ..Default::default()
    };
    let _ = unsafe { RegisterClassExW(&wc) };

    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    let mon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let work = if unsafe { GetMonitorInfoW(mon, &mut mi) }.as_bool() {
        mi.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: unsafe { GetSystemMetrics(SM_CXSCREEN) },
            bottom: unsafe { GetSystemMetrics(SM_CYSCREEN) },
        }
    };

    let dpi = unsafe { GetDpiForSystem() }.max(96);
    let scale = dpi as f32 / 96.0;
    let w_dip = 440.0f32;
    let h_dip = 448.0f32;
    let ww = (work.right - work.left).max(320);
    let wh = (work.bottom - work.top).max(300);
    let pw = ((w_dip * scale).round() as i32).min(ww - 24);
    let ph = ((h_dip * scale).round() as i32).min(wh - 24);
    let x = work.left + (ww - pw) / 2;
    let y = work.top + (wh - ph) / 2;

    let title_w = to_wide_z("Night light settings");
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_POPUP | WS_CLIPCHILDREN,
            x,
            y,
            pw,
            ph,
            None,
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        return;
    };

    let real_dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    let real_scale = real_dpi as f32 / 96.0;
    let dark = want_dark();
    apply_frame(hwnd, dark, true);
    let pref = DWMWCP_ROUND;
    let border_col = COLORREF(if dark { 0x0046_4852 } else { 0x00D0_D4DC });
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border_col as *const _ as _, 4);
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }
    let (ar, ag, ab) = adaptive_accent(dark);
    let accent = c_rgba(ar, ag, ab, 1.0);

    *DLG.borrow_mut() = Some(DlgState {
        hwnd,
        w: pw as f32 / real_scale,
        h: ph as f32 / real_scale,
        scale: real_scale,
        dark,
        accent,
        hover: 0,
        dragging_slider: false,
        tracking: false,
    });
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}
