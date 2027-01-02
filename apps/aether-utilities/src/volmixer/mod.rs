//! AetherRS Volume Mixer (`aethervolmixer.exe`).
//! Win11 Mica Volume Mixer using Windows Core Audio (IMMDeviceEnumerator, IAudioEndpointVolume,
//! IAudioSessionManager2, ISimpleAudioVolume, IAudioMeterInformation) for live master volume,
//! the microphone, per-app sliders & mute, and lightweight 144 Hz partial-strip live audio meters.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Instant;

use windows::core::{Interface, PCWSTR, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{
    CloseHandle, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, DeleteObject, EndPaint, GetDC, GetDIBits, GetObjectW,
    InvalidateRect, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC,
    PAINTSTRUCT,
};
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, EDataFlow, IAudioSessionControl2, IAudioSessionManager2,
    IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateEventW, CreateWaitableTimerExW, CreateWaitableTimerW, OpenProcess,
    QueryFullProcessImageNameW, SetEvent, SetWaitableTimer, WaitForMultipleObjects,
    WaitForSingleObject, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, INFINITE, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, TIMER_ALL_ACCESS,
};
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use aether_core::uia::Role;
use aether_shell_core::devices::audio_devices;
use aether_ui::caption::CaptionButton;
use crate::app_frame::{apply_frame, restore_window, save_window, settings_msg, want_dark};
use crate::canvas::{Canvas, Color, Font, Rect};
use crate::chrome;
use crate::wide::{pcw, to_wide_z};

const CLASS: &str = "AetherRSVolMixer";
const TIMER_REFRESH: usize = 1;
const WM_APP_METER: u32 = WM_APP + 17;

/// Pacer thread operating modes:
/// - PAUSED: window minimized -> infinite wait on event (0 wakeups/s, 0.00% CPU)
/// - IDLE: all channels silent -> ~5.5 Hz lightweight probe, zero redraws
/// - FAST: live audio active or bar decaying -> 144 Hz high-res waitable timer (no global timeBeginPeriod)
const MODE_PAUSED: u8 = 0;
const MODE_IDLE: u8 = 1;
const MODE_FAST: u8 = 2;

/// Relative due time in 100 ns units (negative = relative):
/// 6.944 ms => 144 Hz (>120 fps), 180 ms => silent idle probe.
const FAST_INTERVAL_100NS: i64 = -69_444;
const IDLE_INTERVAL_100NS: i64 = -1_800_000;

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let (r, g, b) = crate::app_frame::adaptive_accent(want_dark());
    rgba(r, g, b, 1.0)
}

/// Premultiplied top-down BGRA icon cached once per session (eliminates per-frame GDI GetIconInfo/GetDIBits).
struct CachedIcon {
    px: Vec<u32>,
    w: i32,
    h: i32,
}

fn extract_cached_icon(h: HICON) -> Option<CachedIcon> {
    let mut ii = ICONINFO::default();
    if unsafe { GetIconInfo(h, &mut ii) }.is_err() {
        return None;
    }
    let color_bmp = ii.hbmColor;
    let mask_bmp = ii.hbmMask;
    let mut result = None;
    unsafe {
        if !color_bmp.0.is_null() {
            let mut bm = BITMAP::default();
            if GetObjectW(
                color_bmp.into(),
                std::mem::size_of::<BITMAP>() as i32,
                Some(&mut bm as *mut _ as *mut _),
            ) > 0
                && bm.bmWidth > 0
                && bm.bmHeight > 0
            {
                let sw = bm.bmWidth;
                let sh = bm.bmHeight;
                let n = (sw * sh) as usize;
                let mut px = vec![0u32; n];
                let mut bi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: sw,
                        biHeight: -sh,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let hdc = GetDC(None);
                if !hdc.0.is_null() {
                    if GetDIBits(
                        hdc,
                        color_bmp,
                        0,
                        sh as u32,
                        Some(px.as_mut_ptr() as *mut _),
                        &mut bi,
                        DIB_RGB_COLORS,
                    ) > 0
                    {
                        let has_alpha = px.iter().any(|&p| (p >> 24) != 0);
                        if !has_alpha && !mask_bmp.0.is_null() {
                            let mut mpx = vec![0u32; n];
                            if GetDIBits(
                                hdc,
                                mask_bmp,
                                0,
                                sh as u32,
                                Some(mpx.as_mut_ptr() as *mut _),
                                &mut bi,
                                DIB_RGB_COLORS,
                            ) > 0
                            {
                                for (p, &m) in px.iter_mut().zip(mpx.iter()) {
                                    if (m & 0x00FF_FFFF) == 0 {
                                        *p |= 0xFF00_0000;
                                    } else {
                                        *p = 0;
                                    }
                                }
                            }
                        } else if !has_alpha {
                            for p in px.iter_mut() {
                                if (*p & 0x00FF_FFFF) != 0 {
                                    *p |= 0xFF00_0000;
                                }
                            }
                        }
                        let mut premul = vec![0u32; n];
                        for (dst, &src) in premul.iter_mut().zip(px.iter()) {
                            let a = (src >> 24) & 0xFF;
                            if a == 0 {
                                *dst = 0;
                            } else if a == 255 {
                                *dst = src;
                            } else {
                                let r = (((src >> 16) & 0xFF) * a + 127) / 255;
                                let g = (((src >> 8) & 0xFF) * a + 127) / 255;
                                let b = ((src & 0xFF) * a + 127) / 255;
                                *dst = (a << 24) | (r << 16) | (g << 8) | b;
                            }
                        }
                        result = Some(CachedIcon { px: premul, w: sw, h: sh });
                    }
                    let _ = ReleaseDC(None, hdc);
                }
            }
        }
        if !color_bmp.0.is_null() {
            let _ = DeleteObject(color_bmp.into());
        }
        if !mask_bmp.0.is_null() {
            let _ = DeleteObject(mask_bmp.into());
        }
    }
    result
}

/// Smoothed live audio peak level + floating peak-hold tick (0.0..=1.0), frame-rate independent.
#[derive(Clone, Copy, Default)]
struct PeakMeter {
    level: f32,
    hold: f32,
    hold_sec: f32,
}

/// Maps linear peak (0.0..=1.0) onto a perceptual bar scale so quiet/normal speech sits around
/// mid-bar while loud audio fills into amber/red.
fn shape_peak(raw: f32) -> f32 {
    let r = raw.clamp(0.0, 1.0);
    if r < 0.0015 { 0.0 } else { r.powf(0.58).clamp(0.0, 1.0) }
}

impl PeakMeter {
    /// Advance by `dt` seconds. Returns `true` when the visual bar, hold marker, or dot changed.
    fn step(&mut self, raw: f32, muted: bool, dt: f32) -> bool {
        let prev = (self.level, self.hold);
        let target = if muted { 0.0 } else { shape_peak(raw) };
        let rate = if target >= self.level { 34.0 } else { 7.5 };
        let alpha = 1.0 - (-dt * rate).exp();
        self.level += (target - self.level) * alpha;
        if self.level < 0.0012 && target == 0.0 {
            self.level = 0.0;
        }
        if self.level >= self.hold {
            self.hold = self.level;
            self.hold_sec = 0.36;
        } else if self.hold_sec > 0.0 {
            self.hold_sec = (self.hold_sec - dt).max(0.0);
        } else {
            let drop_rate = 0.24 + 0.85 * (self.hold - self.level);
            self.hold = (self.hold - dt * drop_rate).max(self.level);
            if self.hold < 0.002 && self.level == 0.0 {
                self.hold = 0.0;
            }
        }
        (self.level - prev.0).abs() >= 0.0008 || (self.hold - prev.1).abs() >= 0.0008
    }

    fn busy(&self) -> bool {
        self.level > 0.0 || self.hold > 0.0
    }

    fn dot_alpha(&self, muted: bool) -> f32 {
        if muted {
            return 0.0;
        }
        ((self.level - 0.006) / 0.05).clamp(0.0, 1.0)
    }
}

fn read_peak(meter: Option<&IAudioMeterInformation>) -> f32 {
    meter.and_then(|m| unsafe { m.GetPeakValue() }.ok()).unwrap_or(0.0)
}

#[derive(Clone, Copy)]
enum MeterTarget {
    Master,
    Mic,
    App(usize),
}

/// Cached screen coordinates & clean background pixels for one live meter + its activity dot.
/// Enables sub-0.15 ms partial-strip blits at 144 Hz without redrawing the window.
struct MeterSlot {
    target: MeterTarget,
    bar_dip: Rect,
    outer_clip: Option<Rect>,
    bar_px: (i32, i32, i32, i32),
    bar_bg: Vec<u32>,
    dot_center: (f32, f32),
    dot_px: (i32, i32, i32, i32),
    dot_bg: Vec<u32>,
}

struct PacerShared {
    mode: AtomicU8,
    stop: AtomicBool,
    queued: AtomicBool,
    wake_ev: usize, // Win32 HANDLE
}

struct MeterPacer {
    shared: Arc<PacerShared>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl MeterPacer {
    fn start(hwnd: HWND) -> Option<Self> {
        let wake = unsafe { CreateEventW(None, false, false, PCWSTR::null()) }.ok()?;
        let shared = Arc::new(PacerShared {
            mode: AtomicU8::new(MODE_IDLE),
            stop: AtomicBool::new(false),
            queued: AtomicBool::new(false),
            wake_ev: wake.0 as usize,
        });
        let s = Arc::clone(&shared);
        let hwnd_raw = hwnd.0 as usize;
        let join = std::thread::Builder::new()
            .name("volmixer-meter".into())
            .stack_size(64 * 1024)
            .spawn(move || {
                let wake_h = HANDLE(s.wake_ev as *mut _);
                let timer = unsafe {
                    CreateWaitableTimerExW(
                        None,
                        PCWSTR::null(),
                        CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                        TIMER_ALL_ACCESS.0,
                    )
                    .or_else(|_| CreateWaitableTimerW(None, true, PCWSTR::null()))
                }
                .ok();

                let mut last_mode = u8::MAX;
                while !s.stop.load(Ordering::Acquire) {
                    let mode = s.mode.load(Ordering::Acquire);
                    if mode == MODE_PAUSED {
                        last_mode = MODE_PAUSED;
                        unsafe {
                            let _ = WaitForSingleObject(wake_h, INFINITE);
                        }
                        continue;
                    }
                    let due = if mode == MODE_FAST { FAST_INTERVAL_100NS } else { IDLE_INTERVAL_100NS };
                    if let Some(th) = timer {
                        unsafe {
                            let _ = SetWaitableTimer(th, &due, 0, None, None, false);
                            let hs = [wake_h, th];
                            let w = WaitForMultipleObjects(&hs, false, INFINITE);
                            if s.stop.load(Ordering::Acquire) {
                                break;
                            }
                            if w == WAIT_OBJECT_0 {
                                // Mode changed (e.g., idle -> fast or paused): react immediately.
                                let new_mode = s.mode.load(Ordering::Acquire);
                                if new_mode == MODE_FAST && last_mode != MODE_FAST {
                                    last_mode = new_mode;
                                    if !s.queued.swap(true, Ordering::AcqRel) {
                                        let _ = PostMessageW(
                                            Some(HWND(hwnd_raw as *mut _)),
                                            WM_APP_METER,
                                            WPARAM(0),
                                            LPARAM(0),
                                        );
                                    }
                                }
                                continue;
                            }
                        }
                    } else {
                        let ms = if mode == MODE_FAST { 7 } else { 180 };
                        std::thread::sleep(std::time::Duration::from_millis(ms));
                    }
                    last_mode = mode;
                    if !s.stop.load(Ordering::Acquire) && !s.queued.swap(true, Ordering::AcqRel) {
                        unsafe {
                            let _ = PostMessageW(
                                Some(HWND(hwnd_raw as *mut _)),
                                WM_APP_METER,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                }
                if let Some(th) = timer {
                    unsafe { let _ = CloseHandle(th); }
                }
            })
            .ok()?;
        Some(Self { shared, join: Some(join) })
    }

    fn set_mode(&self, mode: u8) {
        if self.shared.mode.swap(mode, Ordering::AcqRel) != mode {
            unsafe {
                let _ = SetEvent(HANDLE(self.shared.wake_ev as *mut _));
            }
        }
    }

    fn ack(&self) {
        self.shared.queued.store(false, Ordering::Release);
    }

    fn stop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        unsafe {
            let _ = SetEvent(HANDLE(self.shared.wake_ev as *mut _));
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
        unsafe {
            let _ = CloseHandle(HANDLE(self.shared.wake_ev as *mut _));
        }
    }
}

struct SessionRow {
    pid: u32,
    name: String,
    icon: Option<CachedIcon>,
    vol: f32,
    muted: bool,
    simple: ISimpleAudioVolume,
    meters: Vec<IAudioMeterInformation>,
    peak: PeakMeter,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    MasterMute,
    MasterSlider,
    AppMute(usize),
    AppSlider(usize),
    MicMute,
    MicSlider,
    /// Choose another speaker or another microphone.
    OutputDevice,
    InputDevice,
    AudioRouting,
    ResetAll,
    Refresh,
}

/// The microphone Windows uses.
struct Mic {
    name: String,
    level: f32,
    muted: bool,
    endpoint: IAudioEndpointVolume,
    meter: Option<IAudioMeterInformation>,
    peak: PeakMeter,
}

struct AppState {
    hwnd: HWND,
    dark: bool,
    accent: Color,
    scale: f32,
    w: f32,
    h: f32,
    device_name: String,
    master_vol: f32,
    master_muted: bool,
    endpoint: Option<IAudioEndpointVolume>,
    master_meter: Option<IAudioMeterInformation>,
    master_peak: PeakMeter,
    mic: Option<Mic>,
    sessions: Vec<SessionRow>,
    canvas: Option<Canvas>,
    meter_slots: Vec<MeterSlot>,
    pacer: Option<MeterPacer>,
    last_meter_tick: Instant,
    silent_sec: f32,
    paused: bool,
    dragging: Option<(Hit, Rect)>,
    scroll: f32,
    hover: Option<usize>,
    cap_hot: Option<CaptionButton>,
    hits: Vec<(Rect, Hit)>,
    tracking: bool,
    msg_settings: u32,
}

thread_local! {
    static STATE: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
}

/// Full path of a running program.
pub fn program_path(pid: u32) -> Option<String> {
    aether_core::proc::program_path(pid)
}

/// Friendly name of a running program: its description, else its file name.
pub fn program_name(pid: u32) -> String {
    aether_core::proc::program_name(pid)
}

/// Friendly name (the program's description, else its file name) and cached BGRA icon at `px` pixels.
fn proc_info(pid: u32, px: i32) -> (String, Option<CachedIcon>) {
    if pid == 0 {
        return ("System Sounds".into(), None);
    }
    let Ok(h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return (format!("Process {pid}"), None);
    };
    let mut buf = vec![0u16; 512];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }.is_ok();
    let _ = unsafe { CloseHandle(h) };
    if !ok || len == 0 {
        return (format!("Process {pid}"), None);
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    let desc = aether_core::pe_info::version_field(&path, "FileDescription")
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty());
    let name = desc
        .or_else(|| std::path::Path::new(&path).file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_else(|| format!("Process {pid}"));
    let mut file = [0u16; 260];
    let mut out = [HICON::default(); 1];
    let w: Vec<u16> = path.encode_utf16().collect();
    if w.len() < file.len() {
        file[..w.len()].copy_from_slice(&w);
        unsafe {
            let _ = PrivateExtractIconsW(&file, 0, px, px, Some(&mut out), None, 0);
        }
    }
    let icon = if !out[0].is_invalid() {
        let cached = extract_cached_icon(out[0]);
        let _ = unsafe { DestroyIcon(out[0]) };
        cached
    } else {
        None
    };
    (name, icon)
}

/// The device Windows uses for playing or recording, with its name.
fn default_device(en: &IMMDeviceEnumerator, flow: EDataFlow) -> Option<(IMMDevice, Option<String>)> {
    unsafe {
        let dev = en.GetDefaultAudioEndpoint(flow, eConsole).ok()?;
        let name = dev
            .OpenPropertyStore(STGM_READ)
            .and_then(|p| p.GetValue(&PKEY_Device_FriendlyName))
            .map(|v| v.to_string());
        Some((dev, name.ok().filter(|n| !n.is_empty())))
    }
}

/// Its volume, the level and whether it is muted.
fn endpoint_of(dev: &IMMDevice) -> Option<(IAudioEndpointVolume, f32, bool)> {
    unsafe {
        let ep = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()?;
        let (level, muted) = (ep.GetMasterVolumeLevelScalar().unwrap_or(0.5), ep.GetMute().is_ok_and(|b| b.as_bool()));
        Some((ep, level, muted))
    }
}

/// Height of the card of the microphone with the space below it.
const MIC_H: f32 = 84.0;
const APP_ROW_H: f32 = 68.0;
const APP_ROW_STRIDE: f32 = 72.0;

fn dip_to_px_rect(r: Rect, scale: f32, pad: i32) -> (i32, i32, i32, i32) {
    let x0 = (r.left * scale).floor() as i32 - pad;
    let y0 = (r.top * scale).floor() as i32 - pad;
    let x1 = (r.right * scale).ceil() as i32 + pad;
    let y1 = (r.bottom * scale).ceil() as i32 + pad;
    (x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
}

fn draw_meter_bar(c: &Canvas, dark: bool, r: Rect, peak: PeakMeter, muted: bool, outer_clip: Option<Rect>) {
    let meter_bg = if dark { rgba(255, 255, 255, 0.08) } else { rgba(0, 0, 0, 0.09) };
    let tick_col = if dark { rgba(255, 255, 255, 0.90) } else { rgba(28, 30, 38, 0.78) };
    let green = rgba(34, 197, 94, 1.0);
    let teal = rgba(45, 212, 191, 1.0);
    let amber = rgba(245, 158, 11, 1.0);
    let red = rgba(239, 68, 68, 1.0);

    let rad = ((r.bottom - r.top) * 0.5).max(1.5);
    c.set_clip(outer_clip);
    c.fill(r, rad, meter_bg);
    let w = (r.right - r.left).max(1.0);
    if !muted && peak.level > 0.0012 {
        let fw = (w * peak.level.clamp(0.0, 1.0)).clamp(1.0, w);
        let mut clip_r = Rect { left: r.left, top: r.top, right: r.left + fw, bottom: r.bottom };
        if let Some(oc) = outer_clip {
            clip_r.left = clip_r.left.max(oc.left);
            clip_r.top = clip_r.top.max(oc.top);
            clip_r.right = clip_r.right.min(oc.right);
            clip_r.bottom = clip_r.bottom.min(oc.bottom);
        }
        if clip_r.right > clip_r.left && clip_r.bottom > clip_r.top {
            c.set_clip(Some(clip_r));
            let x1 = r.left + w * 0.65;
            let x2 = r.left + w * 0.87;
            let r_seg = rad.min(fw * 0.5);
            c.fill_across(Rect { left: r.left, top: r.top, right: x1 + 1.0, bottom: r.bottom }, r_seg, green, teal);
            if r.left + fw > x1 {
                c.fill_across(Rect { left: x1, top: r.top, right: x2 + 1.0, bottom: r.bottom }, 0.0, teal, amber);
            }
            if r.left + fw > x2 {
                c.fill_across(Rect { left: x2, top: r.top, right: r.right, bottom: r.bottom }, rad, amber, red);
            }
            c.set_clip(outer_clip);
        }
    }
    if !muted && peak.hold > 0.015 {
        let hx = (r.left + w * peak.hold.clamp(0.0, 1.0) - 1.0).clamp(r.left, r.right - 2.0);
        c.fill(Rect { left: hx, top: r.top, right: hx + 2.0, bottom: r.bottom }, 1.0, tick_col);
    }
}

fn draw_live_dot(c: &Canvas, center: (f32, f32), peak: PeakMeter, muted: bool, outer_clip: Option<Rect>) {
    let a = peak.dot_alpha(muted);
    if a > 0.02 {
        c.set_clip(outer_clip);
        c.circle(center.0, center.1, 3.5, rgba(34, 197, 94, a));
    }
}

impl AppState {
    /// Where the list of programs starts: below the card of the microphone, when there is one.
    fn apps_top(&self) -> f32 {
        224.0 + if self.mic.is_some() { MIC_H } else { 0.0 }
    }

    fn pause_activity(&mut self) {
        if self.paused {
            return;
        }
        self.paused = true;
        self.canvas = None;
        self.meter_slots.clear();
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_REFRESH);
        }
        if let Some(p) = &self.pacer {
            p.set_mode(MODE_PAUSED);
        }
    }

    fn resume_activity(&mut self) {
        if !self.paused {
            return;
        }
        self.paused = false;
        self.silent_sec = 0.0;
        self.last_meter_tick = Instant::now();
        unsafe {
            let _ = SetTimer(Some(self.hwnd), TIMER_REFRESH, 1000, None);
        }
        if let Some(p) = &self.pacer {
            p.set_mode(MODE_IDLE);
        }
    }

    /// Sample all live audio peak meters and blit ONLY the small changed strips directly to screen
    /// at 144 Hz (zero full-window redraws, zero icon/text/UIA work).
    fn tick_meters_fast(&mut self) {
        if let Some(p) = &self.pacer {
            p.ack();
        }
        if self.paused || unsafe { IsIconic(self.hwnd) }.as_bool() {
            return;
        }

        let now = Instant::now();
        let dt = now.duration_since(self.last_meter_tick).as_secs_f32().clamp(0.001, 0.05);
        self.last_meter_tick = now;

        let mut any_busy = false;
        let mp = read_peak(self.master_meter.as_ref());
        let master_dirty = self.master_peak.step(mp, self.master_muted, dt);
        any_busy |= self.master_peak.busy() || (!self.master_muted && mp >= 0.0015);

        let mut mic_dirty = false;
        if let Some(m) = &mut self.mic {
            let rp = read_peak(m.meter.as_ref());
            mic_dirty = m.peak.step(rp, m.muted, dt);
            any_busy |= m.peak.busy() || (!m.muted && rp >= 0.0015);
        }

        let mut app_dirty = vec![false; self.sessions.len()];
        for (i, s) in self.sessions.iter_mut().enumerate() {
            let mut rp = 0.0f32;
            for meter in &s.meters {
                let v = unsafe { meter.GetPeakValue() }.unwrap_or(0.0);
                if v > rp {
                    rp = v;
                }
            }
            app_dirty[i] = s.peak.step(rp, s.muted, dt);
            any_busy |= s.peak.busy() || (!s.muted && rp >= 0.0015);
        }

        if any_busy {
            self.silent_sec = 0.0;
            if let Some(p) = &self.pacer {
                p.set_mode(MODE_FAST);
            }
        } else {
            self.silent_sec += dt;
            if self.silent_sec >= 0.35 {
                if let Some(p) = &self.pacer {
                    p.set_mode(MODE_IDLE);
                }
            }
        }

        let any_dirty = master_dirty || mic_dirty || app_dirty.iter().any(|&d| d);
        if !any_dirty {
            return;
        }

        let Some(c) = self.canvas.as_ref() else {
            let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
            return;
        };
        let hdc = unsafe { GetDC(Some(self.hwnd)) };
        if hdc.0.is_null() {
            return;
        }

        c.set_mica(true);
        for slot in &self.meter_slots {
            let (dirty, peak, muted) = match slot.target {
                MeterTarget::Master => (master_dirty, self.master_peak, self.master_muted),
                MeterTarget::Mic => match &self.mic {
                    Some(m) => (mic_dirty, m.peak, m.muted),
                    None => continue,
                },
                MeterTarget::App(i) => match self.sessions.get(i) {
                    Some(s) => (*app_dirty.get(i).unwrap_or(&false), s.peak, s.muted),
                    None => continue,
                },
            };
            if !dirty {
                continue;
            }
            let (bx, by, bw, bh) = slot.bar_px;
            c.paste_rect(bx, by, bw, bh, &slot.bar_bg);
            draw_meter_bar(c, self.dark, slot.bar_dip, peak, muted, slot.outer_clip);
            c.blit_rect(hdc, bx, by, bw, bh);

            let (dx, dy, dw, dh) = slot.dot_px;
            if dw > 0 && dh > 0 {
                c.paste_rect(dx, dy, dw, dh, &slot.dot_bg);
                draw_live_dot(c, slot.dot_center, peak, muted, slot.outer_clip);
                c.blit_rect(hdc, dx, dy, dw, dh);
            }
        }
        c.set_clip(None);
        let _ = unsafe { ReleaseDC(Some(self.hwnd), hdc) };
    }

    /// Everything on screen that can change by itself.
    fn levels(&self) -> Vec<(f32, bool)> {
        let mic = self.mic.iter().map(|m| (m.level, m.muted));
        std::iter::once((self.master_vol, self.master_muted))
            .chain(mic)
            .chain(self.sessions.iter().map(|s| (s.vol, s.muted)))
            .collect()
    }

    fn reload_audio(&mut self) {
        self.sessions.clear();
        self.endpoint = None;
        self.master_meter = None;
        self.master_peak = PeakMeter::default();
        self.mic = None;
        self.device_name = "No output device".into();
        self.master_vol = 0.0;
        self.master_muted = true;

        let Ok(en) = (unsafe {
            CoCreateInstance::<_, IMMDeviceEnumerator>(
                &MMDeviceEnumerator,
                None::<&windows::core::IUnknown>,
                CLSCTX_INPROC_SERVER,
            )
        }) else {
            return;
        };
        self.mic = default_device(&en, eCapture).and_then(|(dev, name)| {
            let (endpoint, level, muted) = endpoint_of(&dev)?;
            let meter = unsafe { dev.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None) }.ok();
            Some(Mic {
                name: name.unwrap_or_else(|| "Audio device".into()),
                level,
                muted,
                endpoint,
                meter,
                peak: PeakMeter::default(),
            })
        });
        let Some((dev, name)) = default_device(&en, eRender) else {
            return;
        };
        self.device_name = name.unwrap_or_else(|| "Default Output Device".into());
        if let Some((ep, vol, muted)) = endpoint_of(&dev) {
            (self.master_vol, self.master_muted) = (vol, muted);
            self.endpoint = Some(ep);
        }
        self.master_meter = unsafe { dev.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None) }.ok();
        if let Ok(mgr) = unsafe { dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) } {
            if let Ok(list) = unsafe { mgr.GetSessionEnumerator() } {
                let count = unsafe { list.GetCount() }.unwrap_or(0);
                for i in 0..count {
                    let Ok(ctrl) = (unsafe { list.GetSession(i) }) else { continue };
                    let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else { continue };
                    let Ok(simple) = ctrl.cast::<ISimpleAudioVolume>() else { continue };
                    let meter = ctrl.cast::<IAudioMeterInformation>().ok();
                    let pid = unsafe { ctrl2.GetProcessId() }.unwrap_or(0);
                    let is_sys = unsafe { ctrl2.IsSystemSoundsSession() } == windows::Win32::Foundation::S_OK;
                    let (mut name, icon) = if is_sys {
                        ("System Sounds".into(), None)
                    } else {
                        proc_info(pid, (26.0 * self.scale).round() as i32)
                    };
                    if let Ok(dn) = unsafe { ctrl.GetDisplayName() } {
                        if !dn.0.is_null() {
                            let s = unsafe { dn.to_string() }.unwrap_or_default();
                            if !s.is_empty() && !s.starts_with('@') {
                                name = s;
                            }
                        }
                    }
                    let vol = unsafe { simple.GetMasterVolume() }.unwrap_or(1.0);
                    let muted = unsafe { simple.GetMute() }.map(|b| b.as_bool()).unwrap_or(false);
                    if let Some(existing) = self.sessions.iter_mut().find(|s| s.pid == pid && s.name == name) {
                        if let Some(m) = meter {
                            existing.meters.push(m);
                        }
                        continue;
                    }
                    let mut meters = Vec::new();
                    if let Some(m) = meter {
                        meters.push(m);
                    }
                    self.sessions.push(SessionRow {
                        pid,
                        name,
                        icon,
                        vol,
                        muted,
                        simple,
                        meters,
                        peak: PeakMeter::default(),
                    });
                }
            }
        }
    }

    fn apply_slider(&mut self, target: Hit, r: Rect, x_dip: f32) {
        let frac = ((x_dip - r.left) / (r.right - r.left).max(1.0)).clamp(0.0, 1.0);
        match target {
            Hit::MasterSlider => {
                self.master_vol = frac;
                if let Some(ep) = &self.endpoint {
                    let _ = unsafe { ep.SetMasterVolumeLevelScalar(frac, std::ptr::null()) };
                }
            }
            Hit::MicSlider => {
                if let Some(m) = &mut self.mic {
                    m.level = frac;
                    let _ = unsafe { m.endpoint.SetMasterVolumeLevelScalar(frac, std::ptr::null()) };
                }
            }
            Hit::AppSlider(i) => {
                if let Some(s) = self.sessions.get_mut(i) {
                    s.vol = frac;
                    let _ = unsafe { s.simple.SetMasterVolume(frac, std::ptr::null()) };
                }
            }
            _ => {}
        }
    }

    fn role(&self, hit: &Hit) -> Role {
        let percent = |v: f32| Role::Slider(f64::from(v * 100.0).round(), 0.0, 100.0);
        match *hit {
            Hit::MasterSlider => percent(self.master_vol),
            Hit::AppSlider(i) => percent(self.sessions.get(i).map_or(0.0, |s| s.vol)),
            Hit::MicSlider => percent(self.mic.as_ref().map_or(0.0, |m| m.level)),
            Hit::MasterMute => Role::Switch(self.master_muted),
            Hit::MicMute => Role::Switch(self.mic.as_ref().is_some_and(|m| m.muted)),
            Hit::AppMute(i) => Role::Switch(self.sessions.get(i).is_some_and(|s| s.muted)),
            _ => Role::Button,
        }
    }

    fn paint(&mut self, hdc: HDC) {
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        let rebuild = match self.canvas.as_ref() {
            Some(cv) => cv.w != pw || cv.h != ph || (cv.scale - self.scale).abs() > 0.001,
            None => true,
        };
        if rebuild {
            self.canvas = Canvas::new(pw, ph, self.scale);
        }
        let Some(c) = self.canvas.take() else { return };
        c.set_clip(None);
        self.paint_inner(&c);
        c.blit_told(hdc, &self.hits, |h| Some(self.role(h)));
        self.canvas = Some(c);
    }

    fn paint_inner(&mut self, c: &Canvas) {
        c.set_mica(true);
        c.backdrop(self.dark);
        let mut hits: Vec<(Rect, Hit)> = Vec::new();
        let mut slots: Vec<MeterSlot> = Vec::with_capacity(self.sessions.len() + 2);

        let dark = self.dark;
        let scale = self.scale;
        let text = if dark { rgba(245, 245, 248, 1.0) } else { rgba(24, 24, 28, 1.0) };
        let sub = if dark { rgba(168, 172, 182, 1.0) } else { rgba(96, 100, 110, 1.0) };
        let card = if dark { rgba(255, 255, 255, 0.055) } else { rgba(255, 255, 255, 0.84) };
        let border = if dark { rgba(255, 255, 255, 0.08) } else { rgba(0, 0, 0, 0.08) };
        let btn_bg = if dark { rgba(255, 255, 255, 0.08) } else { rgba(255, 255, 255, 0.90) };
        let btn_hov = if dark { rgba(255, 255, 255, 0.14) } else { rgba(238, 238, 244, 0.98) };
        let track = if dark { rgba(255, 255, 255, 0.14) } else { rgba(0, 0, 0, 0.14) };

        let f_h1 = Font::new("Segoe UI Variable Display", 17.5, 600, false, scale);
        let f_sec = Font::new("Segoe UI Variable Text", 13.0, 600, false, scale);
        let f_body = Font::new("Segoe UI Variable Text", 13.0, 500, false, scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, scale);
        let f_btn = Font::new("Segoe UI Variable Text", 12.0, 600, true, scale);
        let f_ico = Font::new("Segoe Fluent Icons", 15.0, 400, true, scale);
        let f_arrow = Font::new("Segoe Fluent Icons", 8.0, 400, true, scale);

        chrome::draw_titlebar(
            c,
            self.hwnd,
            self.w,
            scale,
            dark,
            self.accent,
            Some("\u{E767}"),
            "Volume Mixer",
            self.cap_hot,
        );

        let pad = 18.0;
        let hdr_y = 44.0f32;
        c.text("Output & apps", &f_h1, Rect { left: pad, top: hdr_y, right: self.w - 280.0, bottom: hdr_y + 28.0 }, text);

        let ref_r = Rect { left: self.w - pad - 76.0, top: hdr_y + 1.0, right: self.w - pad, bottom: hdr_y + 28.0 };
        let rst_r = Rect { left: ref_r.left - 82.0, top: hdr_y + 1.0, right: ref_r.left - 6.0, bottom: hdr_y + 28.0 };
        let rte_r = Rect { left: rst_r.left - 104.0, top: hdr_y + 1.0, right: rst_r.left - 6.0, bottom: hdr_y + 28.0 };
        for (r, lbl, h) in [
            (rte_r, "App routing", Hit::AudioRouting),
            (rst_r, "Reset all", Hit::ResetAll),
            (ref_r, "Refresh", Hit::Refresh),
        ] {
            let idx = hits.len();
            c.fill(r, 7.5, if self.hover == Some(idx) { btn_hov } else { btn_bg });
            c.stroke(r, 7.5, border, 1.0);
            c.text(lbl, &f_btn, r, text);
            hits.push((r, h));
        }

        let draw_slider = |hits: &mut Vec<(Rect, Hit)>, sr: Rect, val: f32, muted: bool, hit: Hit| {
            let cy = (sr.top + sr.bottom) * 0.5;
            c.fill(Rect { left: sr.left, top: cy - 3.0, right: sr.right, bottom: cy + 3.0 }, 3.0, track);
            let fw = (sr.right - sr.left) * val.clamp(0.0, 1.0);
            let col = if muted { sub } else { self.accent };
            if fw > 1.0 {
                c.fill(Rect { left: sr.left, top: cy - 3.0, right: sr.left + fw, bottom: cy + 3.0 }, 3.0, col);
            }
            let kx = sr.left + fw;
            c.circle(kx, cy, 10.5, Color { a: if muted { 0.10 } else { 0.18 }, ..col });
            c.circle(kx, cy, 8.0, if dark { rgba(244, 246, 250, 1.0) } else { rgba(255, 255, 255, 1.0) });
            c.circle(kx, cy, 4.5, col);
            hits.push((sr, hit));
        };

        // Helper: snapshot clean background pixels before painting the live meter & dot, so 144 Hz ticks
        // can restore + repaint only that tiny strip with zero alpha buildup.
        let mut paint_and_record_meter =
            |target: MeterTarget, bar_dip: Rect, dot_center: (f32, f32), peak: PeakMeter, muted: bool, outer_clip: Option<Rect>| {
                let bar_px = dip_to_px_rect(bar_dip, scale, 1);
                let bar_bg = c.copy_rect(bar_px.0, bar_px.1, bar_px.2, bar_px.3);
                let dot_rect = Rect {
                    left: dot_center.0 - 4.5,
                    top: dot_center.1 - 4.5,
                    right: dot_center.0 + 4.5,
                    bottom: dot_center.1 + 4.5,
                };
                let dot_px = dip_to_px_rect(dot_rect, scale, 1);
                let dot_bg = c.copy_rect(dot_px.0, dot_px.1, dot_px.2, dot_px.3);
                draw_meter_bar(c, dark, bar_dip, peak, muted, outer_clip);
                draw_live_dot(c, dot_center, peak, muted, outer_clip);
                slots.push(MeterSlot {
                    target,
                    bar_dip,
                    outer_clip,
                    bar_px,
                    bar_bg,
                    dot_center,
                    dot_px,
                    dot_bg,
                });
            };

        // Master output device card
        let mr = Rect { left: pad, top: 82.0, right: self.w - pad, bottom: 186.0 };
        chrome::draw_card(c, mr, 12.0, dark, card, border);
        let sys_w = c.text_w(&crate::lang::tr("System"), &f_sec);
        c.text("System", &f_sec, Rect { left: mr.left + 14.0, top: mr.top + 11.0, right: mr.left + 160.0, bottom: mr.top + 29.0 }, text);
        let device = |hits: &mut Vec<(Rect, Hit)>, name: &str, left: f32, top: f32, hit: Hit| {
            let w = (c.text_w(name, &f_sub) + 8.0).min(mr.right - 40.0 - left);
            let r = Rect { left: left - 6.0, top, right: left + w + 18.0, bottom: top + 20.0 };
            if self.hover == Some(hits.len()) {
                c.fill(r, 6.0, btn_hov);
            }
            c.text(name, &f_sub, Rect { left, top: top + 1.0, right: left + w, bottom: top + 19.0 }, sub);
            c.text("\u{E70D}", &f_arrow, Rect { left: left + w, top, right: left + w + 14.0, bottom: top + 20.0 }, sub);
            hits.push((r, hit));
        };
        let has_output = self.endpoint.is_some();
        device(&mut hits, &self.device_name, mr.left + 14.0, mr.top + 28.0, Hit::OutputDevice);
        let mpct = if has_output {
            format!("{}%", (self.master_vol * 100.0).round() as i32)
        } else {
            "--".into()
        };
        let mpw = c.text_w(&mpct, &f_sec) + 6.0;
        c.text(&mpct, &f_sec, Rect { left: mr.right - 14.0 - mpw, top: mr.top + 59.0, right: mr.right - 14.0, bottom: mr.top + 79.0 }, if has_output { text } else { sub });

        let mm_r = Rect { left: mr.left + 14.0, top: mr.top + 55.0, right: mr.left + 44.0, bottom: mr.top + 83.0 };
        let mmi = hits.len();
        c.fill(mm_r, 7.0, if has_output && self.hover == Some(mmi) { btn_hov } else { btn_bg });
        c.text(if self.master_muted { "\u{E74F}" } else { "\u{E767}" }, &f_ico, mm_r, if !has_output { sub } else if self.master_muted { rgba(224, 82, 82, 1.0) } else { text });
        if has_output {
            hits.push((mm_r, Hit::MasterMute));
            draw_slider(&mut hits, Rect { left: mr.left + 56.0, top: mr.top + 57.0, right: mr.right - 64.0, bottom: mr.top + 81.0 }, self.master_vol, self.master_muted, Hit::MasterSlider);
        } else {
            c.text("No output device", &f_sub, Rect { left: mr.left + 56.0, top: mr.top + 59.0, right: mr.right - 64.0, bottom: mr.top + 79.0 }, sub);
        }
        paint_and_record_meter(
            MeterTarget::Master,
            Rect { left: mr.left + 56.0, top: mr.top + 87.0, right: mr.right - 64.0, bottom: mr.top + 93.0 },
            (mr.left + 24.0 + sys_w, mr.top + 20.0),
            self.master_peak,
            self.master_muted,
            None,
        );

        // The microphone, when there is one
        if let Some(m) = &self.mic {
            let r = Rect { left: pad, top: 194.0, right: self.w - pad, bottom: 194.0 + MIC_H - 8.0 };
            chrome::draw_card(c, r, 12.0, dark, card, border);
            let title = "Microphone";
            let tw = c.text_w(&crate::lang::tr(title), &f_sec);
            c.text(title, &f_sec, Rect { left: r.left + 14.0, top: r.top + 9.0, right: r.left + 28.0 + tw, bottom: r.top + 27.0 }, text);
            device(&mut hits, &m.name, r.left + 36.0 + tw, r.top + 8.0, Hit::InputDevice);
            let pct = format!("{}%", (m.level * 100.0).round() as i32);
            let pw = c.text_w(&pct, &f_sec) + 6.0;
            c.text(&pct, &f_sec, Rect { left: r.right - 14.0 - pw, top: r.top + 33.0, right: r.right - 14.0, bottom: r.top + 53.0 }, text);
            let b = Rect { left: r.left + 14.0, top: r.top + 30.0, right: r.left + 44.0, bottom: r.top + 57.0 };
            c.fill(b, 7.0, if self.hover == Some(hits.len()) { btn_hov } else { btn_bg });
            c.text(if m.muted { "\u{EC54}" } else { "\u{E720}" }, &f_ico, b, if m.muted { rgba(224, 82, 82, 1.0) } else { text });
            hits.push((b, Hit::MicMute));
            draw_slider(&mut hits, Rect { left: r.left + 56.0, top: r.top + 31.0, right: r.right - 64.0, bottom: r.top + 55.0 }, m.level, m.muted, Hit::MicSlider);
            paint_and_record_meter(
                MeterTarget::Mic,
                Rect { left: r.left + 56.0, top: r.top + 61.0, right: r.right - 64.0, bottom: r.top + 67.0 },
                (r.left + 24.0 + tw, r.top + 18.0),
                m.peak,
                m.muted,
                None,
            );
        }

        // Apps section
        let apps_top = self.apps_top();
        c.text("Apps", &f_sec, Rect { left: pad, top: apps_top - 26.0, right: self.w - pad, bottom: apps_top - 4.0 }, sub);
        let list_r = Rect { left: pad, top: apps_top, right: self.w - pad, bottom: self.h - 16.0 };
        chrome::draw_card(c, list_r, 12.0, dark, card, border);
        c.set_clip(Some(list_r));

        if self.sessions.is_empty() {
            c.text(
                "No active audio apps right now. Play audio in any app and click Refresh.",
                &f_sub,
                Rect { left: list_r.left + 16.0, top: list_r.top + 20.0, right: list_r.right - 16.0, bottom: list_r.top + 44.0 },
                sub,
            );
        } else {
            let mut y = list_r.top + 8.0 - c.glide(1, self.scroll);
            let ico_px = (26.0 * scale).round().max(1.0) as i32;
            for (i, s) in self.sessions.iter().enumerate() {
                let rr = Rect { left: list_r.left + 10.0, top: y, right: list_r.right - 10.0, bottom: y + APP_ROW_H };
                if rr.bottom >= list_r.top && rr.top <= list_r.bottom {
                    if let Some(ic) = &s.icon {
                        let ix = ((rr.left + 2.0) * scale).round() as i32;
                        let iy = ((rr.top + 19.0) * scale).round() as i32;
                        c.blit_premul_bgra(&ic.px, ic.w, ic.h, ix, iy, ico_px, ico_px);
                    } else {
                        c.text(
                            if s.pid == 0 || s.name == "System Sounds" { "\u{E7F5}" } else { "\u{E8D6}" },
                            &f_ico,
                            Rect { left: rr.left + 4.0, top: rr.top + 18.0, right: rr.left + 28.0, bottom: rr.top + 44.0 },
                            sub,
                        );
                    }
                    let name_max_r = rr.right - 68.0;
                    c.text(&s.name, &f_body, Rect { left: rr.left + 36.0, top: rr.top + 6.0, right: name_max_r, bottom: rr.top + 24.0 }, text);
                    let nw = c.text_w(&s.name, &f_body).min((name_max_r - (rr.left + 36.0)).max(0.0));
                    let dot_x = (rr.left + 46.0 + nw).min(rr.right - 56.0);

                    let pct = format!("{}%", (s.vol * 100.0).round() as i32);
                    let pw = c.text_w(&pct, &f_sub) + 6.0;
                    c.text(&pct, &f_sub, Rect { left: rr.right - 6.0 - pw, top: rr.top + 30.0, right: rr.right - 6.0, bottom: rr.top + 50.0 }, sub);

                    let am_r = Rect { left: rr.left + 36.0, top: rr.top + 26.0, right: rr.left + 64.0, bottom: rr.top + 52.0 };
                    let ami = hits.len();
                    c.fill(am_r, 6.0, if self.hover == Some(ami) { btn_hov } else { btn_bg });
                    c.text(if s.muted { "\u{E74F}" } else { "\u{E767}" }, &f_ico, am_r, if s.muted { rgba(224, 82, 82, 1.0) } else { text });
                    hits.push((am_r, Hit::AppMute(i)));

                    draw_slider(&mut hits, Rect { left: rr.left + 74.0, top: rr.top + 28.0, right: rr.right - 52.0, bottom: rr.top + 50.0 }, s.vol, s.muted, Hit::AppSlider(i));
                    paint_and_record_meter(
                        MeterTarget::App(i),
                        Rect { left: rr.left + 74.0, top: rr.top + 55.0, right: rr.right - 52.0, bottom: rr.top + 60.0 },
                        (dot_x, rr.top + 15.0),
                        s.peak,
                        s.muted,
                        Some(list_r),
                    );
                }
                y += APP_ROW_STRIDE;
            }
        }
        c.set_clip(None);

        self.hits = hits;
        self.meter_slots = slots;
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<usize> {
        for (i, &(r, _)) in self.hits.iter().enumerate().rev() {
            if x >= r.left && x <= r.right && y >= r.top && y <= r.bottom {
                return Some(i);
            }
        }
        None
    }
}

/// A menu with the speakers or the microphones at a point of the window; the chosen one is used from then on.
fn choose_device(h: HWND, mic: bool, x: i32, y: i32) {
    let all = if mic { audio_devices::inputs() } else { audio_devices::outputs() };
    let mut pt = POINT { x, y };
    let chosen = unsafe {
        let _ = ClientToScreen(h, &mut pt);
        let Ok(m) = CreatePopupMenu() else { return };
        for (i, d) in all.iter().enumerate() {
            let _own = crate::lang::raw();
            let name = to_wide_z(&d.name.replace('&', "&&"));
            let mark = if d.is_default { MF_CHECKED } else { MF_UNCHECKED };
            let _ = crate::lang::AppendMenuW(m, MF_STRING | mark, i + 1, pcw(&name));
        }
        let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_LEFTBUTTON, pt.x, pt.y, Some(0), h, None).0 as usize;
        let _ = DestroyMenu(m);
        id.checked_sub(1).and_then(|i| all.get(i))
    };
    if chosen.is_some_and(|d| audio_devices::set_default_audio_device(&d.id)) {
        STATE.with(|c| {
            if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                st.reload_audio();
            }
        });
        let _ = unsafe { InvalidateRect(Some(h), None, false) };
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_GETMINMAXINFO {
        crate::app_frame::keep_min_size(h, lp, 420.0, 430.0);
        return LRESULT(0);
    }
    if STATE.with(|c| c.try_borrow().is_err()) {
        return crate::app_frame::busy_message(h, msg, wp, lp);
    }
    let settings_m = STATE.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map_or(0, |s| s.msg_settings));
    if settings_m != 0 && msg == settings_m {
        STATE.with(|c| {
            if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                st.dark = want_dark();
                st.accent = accent_color();
                apply_frame(h, st.dark, true);
                let _ = InvalidateRect(Some(h), None, false);
            }
        });
        return LRESULT(0);
    }

    match msg {
        WM_NCCALCSIZE | WM_NCHITTEST | WM_NCMOUSEMOVE | 0x02A2 | WM_NCLBUTTONDOWN => {
            let mut handled = None;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    handled = chrome::handle_nc_msg(
                        h,
                        msg,
                        wp,
                        lp,
                        st.scale,
                        st.w,
                        st.h,
                        0.0,
                        st.w - chrome::STRIP_W,
                        &mut st.cap_hot,
                    );
                } else if msg == WM_NCCALCSIZE {
                    handled = Some(chrome::nc_calc_size(h, wp, lp));
                }
            });
            if let Some(res) = handled {
                return res;
            }
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => {
            if wp.0 as u32 == SIZE_MINIMIZED {
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.pause_activity();
                    }
                });
                Canvas::release_cached_and_trim();
                return LRESULT(0);
            }
            let pw = (lp.0 & 0xFFFF) as u16 as f32;
            let ph = ((lp.0 >> 16) & 0xFFFF) as u16 as f32;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.w = (pw / st.scale).max(1.0);
                    st.h = (ph / st.scale).max(1.0);
                    st.resume_activity();
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let dpi = (wp.0 & 0xFFFF) as u32;
            let rc = *(lp.0 as *const RECT);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.scale = (dpi.max(96) as f32) / 96.0;
                }
            });
            let _ = SetWindowPos(h, None, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOZORDER | SWP_NOACTIVATE);
            return LRESULT(0);
        }
        WM_APP_METER => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.tick_meters_fast();
                }
            });
            return LRESULT(0);
        }
        WM_TIMER => {
            if wp.0 == TIMER_REFRESH {
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if st.dragging.is_none() && !IsIconic(h).as_bool() {
                            let before = st.levels();
                            if let Some(ep) = &st.endpoint {
                                st.master_vol = ep.GetMasterVolumeLevelScalar().unwrap_or(st.master_vol);
                                st.master_muted = ep.GetMute().map(|b| b.as_bool()).unwrap_or(st.master_muted);
                            }
                            if let Some(m) = &mut st.mic {
                                m.level = m.endpoint.GetMasterVolumeLevelScalar().unwrap_or(m.level);
                                m.muted = m.endpoint.GetMute().map_or(m.muted, |b| b.as_bool());
                            }
                            for s in &mut st.sessions {
                                s.vol = s.simple.GetMasterVolume().unwrap_or(s.vol);
                                s.muted = s.simple.GetMute().map(|b| b.as_bool()).unwrap_or(s.muted);
                            }
                            if st.levels() != before {
                                let _ = InvalidateRect(Some(h), None, false);
                            }
                        }
                    }
                });
            }
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.paint(hdc);
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let (dx, dy) = (px / st.scale, py / st.scale);
                    if let Some((target, sr)) = st.dragging {
                        st.apply_slider(target, sr, dx);
                        let _ = InvalidateRect(Some(h), None, false);
                        return;
                    }
                    if !st.tracking {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                        st.tracking = true;
                    }
                    let cap_changed = chrome::update_client_caption_hover(dx, dy, st.w, &mut st.cap_hot);
                    let hit = st.hit_at(dx, dy);
                    if hit != st.hover || cap_changed {
                        st.hover = hit;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.tracking = false;
                    st.hover = None;
                    st.cap_hot = None;
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) as i16) as f32 / 120.0;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let max_s = (st.sessions.len() as f32 * APP_ROW_STRIDE - (st.h - st.apps_top() - 30.0)).max(0.0);
                    st.scroll = (st.scroll - delta * 40.0).clamp(0.0, max_s);
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let cap_consumed = STATE.with(|c| {
                c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).is_some_and(|st| {
                    chrome::handle_client_caption_click(h, px / st.scale, py / st.scale, st.w)
                })
            });
            if cap_consumed {
                return LRESULT(0);
            }
            let mut choose = None;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let (dx, dy) = (px / st.scale, py / st.scale);
                    if let Some(idx) = st.hit_at(dx, dy) {
                        let (r, hit) = st.hits[idx];
                        match hit {
                            Hit::OutputDevice | Hit::InputDevice => {
                                choose = Some((hit == Hit::InputDevice, (r.left * st.scale) as i32, (r.bottom * st.scale) as i32));
                            }
                            Hit::MicMute => {
                                if let Some(m) = &mut st.mic {
                                    m.muted = !m.muted;
                                    let _ = m.endpoint.SetMute(m.muted, std::ptr::null());
                                }
                            }
                            Hit::MasterMute => {
                                st.master_muted = !st.master_muted;
                                if let Some(ep) = &st.endpoint {
                                    let _ = ep.SetMute(st.master_muted, std::ptr::null());
                                }
                            }
                            Hit::MasterSlider | Hit::MicSlider | Hit::AppSlider(_) => {
                                st.dragging = Some((hit, r));
                                st.apply_slider(hit, r, dx);
                                let _ = SetCapture(h);
                            }
                            Hit::AppMute(i) => {
                                if let Some(s) = st.sessions.get_mut(i) {
                                    s.muted = !s.muted;
                                    let _ = s.simple.SetMute(s.muted, std::ptr::null());
                                }
                            }
                            Hit::AudioRouting => {
                                let verb = to_wide_z("open");
                                let uri = to_wide_z("ms-settings:apps-volume");
                                let _ = windows::Win32::UI::Shell::ShellExecuteW(
                                    Some(h),
                                    pcw(&verb),
                                    pcw(&uri),
                                    PCWSTR::null(),
                                    PCWSTR::null(),
                                    SW_SHOWNORMAL,
                                );
                            }
                            Hit::ResetAll => {
                                for s in &mut st.sessions {
                                    s.vol = 1.0;
                                    s.muted = false;
                                    let _ = s.simple.SetMasterVolume(1.0, std::ptr::null());
                                    let _ = s.simple.SetMute(false, std::ptr::null());
                                }
                            }
                            Hit::Refresh => st.reload_audio(),
                        }
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            if let Some((mic, x, y)) = choose {
                choose_device(h, mic, x, y);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if st.dragging.is_some() {
                        st.dragging = None;
                        let _ = ReleaseCapture();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_KEYDOWN if wp.0 == usize::from(VK_ESCAPE.0) => {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            return LRESULT(0);
        }
        WM_CLOSE => {
            let _ = KillTimer(Some(h), TIMER_REFRESH);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if let Some(mut p) = st.pacer.take() {
                        p.stop();
                    }
                }
            });
            save_window(h, "VolMixerWindow", None);
            let _ = DestroyWindow(h);
            return LRESULT(0);
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

pub fn run() -> i32 {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(CLASS);

    if let Ok(prev) = unsafe { FindWindowW(pcw(&cls_w), PCWSTR::null()) } {
        if !prev.0.is_null() {
            unsafe {
                if IsIconic(prev).as_bool() {
                    let _ = ShowWindow(prev, SW_RESTORE);
                }
                let _ = SetForegroundWindow(prev);
                CoUninitialize();
            }
            return 0;
        }
    }

    let (big, small) = crate::app_frame::load_app_icons();

    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: inst.into(),
        hIcon: big,
        hIconSm: small,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls_w),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96);
    let scale = dpi as f32 / 96.0;
    let title_w = to_wide_z(&crate::lang::tr("Volume Mixer"));
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (540.0 * scale).round() as i32,
            (520.0 * scale).round() as i32,
            None,
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        unsafe { CoUninitialize() };
        return 1;
    };

    let dark = want_dark();
    apply_frame(hwnd, dark, true);
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        chrome::apply_borderless_frame(hwnd);
        let _ = SetTimer(Some(hwnd), TIMER_REFRESH, 1000, None);
    }

    let mut cr = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut cr); }
    let wdpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;
    let pacer = MeterPacer::start(hwnd);

    let mut st = Box::new(AppState {
        hwnd,
        dark,
        accent: accent_color(),
        scale: wdpi,
        w: (cr.right as f32 / wdpi).max(1.0),
        h: (cr.bottom as f32 / wdpi).max(1.0),
        device_name: "Default Output Device".into(),
        master_vol: 0.5,
        master_muted: false,
        endpoint: None,
        master_meter: None,
        master_peak: PeakMeter::default(),
        mic: None,
        sessions: Vec::new(),
        canvas: None,
        meter_slots: Vec::new(),
        pacer,
        last_meter_tick: Instant::now(),
        silent_sec: 0.0,
        paused: false,
        dragging: None,
        scroll: 0.0,
        hover: None,
        cap_hot: None,
        hits: Vec::new(),
        tracking: false,
        msg_settings: settings_msg(),
    });
    st.reload_audio();
    STATE.with(|c| *c.borrow_mut() = Some(st));

    crate::app_frame::follow_title(hwnd, "Volume Mixer");
    aether_shell_core::guide::on(hwnd, "volmixer");
    if !restore_window(hwnd, "VolMixerWindow") {
        crate::app_frame::show_first(hwnd);
    }
    let _ = unsafe { SetForegroundWindow(hwnd) };

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
    STATE.with(|c| *c.borrow_mut() = None);
    unsafe { CoUninitialize() };
    0
}
