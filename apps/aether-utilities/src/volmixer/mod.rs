//! AetherRS Volume Mixer (`aethervolmixer.exe`).
//! Win11 Mica Volume Mixer using Windows Core Audio (IMMDeviceEnumerator, IAudioEndpointVolume,
//! IAudioSessionManager2, ISimpleAudioVolume) for live master volume, the microphone, and per-app sliders & mute.

use std::cell::RefCell;

use windows::core::{Interface, PCWSTR, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{BeginPaint, ClientToScreen, EndPaint, InvalidateRect, HDC, PAINTSTRUCT};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, EDataFlow, IAudioSessionControl2, IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator,
    ISimpleAudioVolume, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, VK_ESCAPE, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use aether_ui::caption::CaptionButton;
use aether_core::uia::Role;
use aether_shell_core::devices::audio_devices;
use crate::canvas::{Canvas, Color, Font, Rect};
use crate::chrome;
use crate::app_frame::{apply_frame, restore_window, save_window, settings_msg, want_dark};
use crate::wide::{pcw, to_wide_z};

const CLASS: &str = "AetherRSVolMixer";
const TIMER_REFRESH: usize = 1;

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let (r, g, b) = crate::app_frame::adaptive_accent(want_dark());
    rgba(r, g, b, 1.0)
}

struct SessionRow {
    pid: u32,
    name: String,
    icon: Option<HICON>,
    vol: f32,
    muted: bool,
    simple: ISimpleAudioVolume,
}

impl Drop for SessionRow {
    fn drop(&mut self) {
        if let Some(h) = self.icon.take() {
            let _ = unsafe { DestroyIcon(h) };
        }
    }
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
    mic: Option<Mic>,
    sessions: Vec<SessionRow>,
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

/// Friendly name (the program's description, else its file name) and icon at `px` pixels.
fn proc_info(pid: u32, px: i32) -> (String, Option<HICON>) {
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
    let desc = aether_core::pe_info::version_field(&path, "FileDescription").map(|d| d.trim().to_string()).filter(|d| !d.is_empty());
    let name = desc
        .or_else(|| std::path::Path::new(&path).file_stem()
        .map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_else(|| format!("Process {pid}"));
    let mut file = [0u16; 260];
    let mut out = [HICON::default(); 1];
    let w: Vec<u16> = path.encode_utf16().collect();
    if w.len() < file.len() {
        file[..w.len()].copy_from_slice(&w);
        // SAFETY: fixed-size, zero-terminated path; the icon is destroyed when the row is dropped.
        unsafe {
            let _ = PrivateExtractIconsW(&file, 0, px, px, Some(&mut out), None, 0);
        }
    }
    let icon = (!out[0].is_invalid()).then_some(out[0]);
    (name, icon)
}

/// The device Windows uses for playing or recording, with its name.
fn default_device(en: &IMMDeviceEnumerator, flow: EDataFlow) -> Option<(IMMDevice, Option<String>)> {
    // SAFETY: questions to interfaces that live for the call.
    unsafe {
        let dev = en.GetDefaultAudioEndpoint(flow, eConsole).ok()?;
        let name = dev.OpenPropertyStore(STGM_READ).and_then(|p| p.GetValue(&PKEY_Device_FriendlyName)).map(|v| v.to_string());
        Some((dev, name.ok().filter(|n| !n.is_empty())))
    }
}

/// Its volume, the level and whether it is muted.
fn endpoint_of(dev: &IMMDevice) -> Option<(IAudioEndpointVolume, f32, bool)> {
    // SAFETY: as above.
    unsafe {
        let ep = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()?;
        let (level, muted) = (ep.GetMasterVolumeLevelScalar().unwrap_or(0.5), ep.GetMute().is_ok_and(|b| b.as_bool()));
        Some((ep, level, muted))
    }
}

/// Height of the card of the microphone with the space below it.
const MIC_H: f32 = 72.0;

impl AppState {
    /// Where the list of programs starts: below the card of the microphone, when there is one.
    fn apps_top(&self) -> f32 {
        212.0 + if self.mic.is_some() { MIC_H } else { 0.0 }
    }

    /// Everything on screen that can change by itself.
    fn levels(&self) -> Vec<(f32, bool)> {
        let mic = self.mic.iter().map(|m| (m.level, m.muted));
        std::iter::once((self.master_vol, self.master_muted)).chain(mic).chain(self.sessions.iter().map(|s| (s.vol, s.muted))).collect()
    }

    fn reload_audio(&mut self) {
        self.sessions.clear();
        self.endpoint = None;
        self.mic = None;
        self.device_name = "Default Output Device".into();

        let Ok(en) = (unsafe { CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER) }) else {
            return;
        };
        self.mic = default_device(&en, eCapture).and_then(|(dev, name)| {
            let (endpoint, level, muted) = endpoint_of(&dev)?;
            Some(Mic { name: name.unwrap_or_else(|| "Audio device".into()), level, muted, endpoint })
        });
        let Some((dev, name)) = default_device(&en, eRender) else {
            return;
        };
        if let Some(name) = name {
            self.device_name = name;
        }
        if let Some((ep, vol, muted)) = endpoint_of(&dev) {
            (self.master_vol, self.master_muted) = (vol, muted);
            self.endpoint = Some(ep);
        }
        if let Ok(mgr) = unsafe { dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) } {
            if let Ok(list) = unsafe { mgr.GetSessionEnumerator() } {
                let count = unsafe { list.GetCount() }.unwrap_or(0);
                for i in 0..count {
                    let Ok(ctrl) = (unsafe { list.GetSession(i) }) else { continue };
                    let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else { continue };
                    let Ok(simple) = ctrl.cast::<ISimpleAudioVolume>() else { continue };
                    let pid = unsafe { ctrl2.GetProcessId() }.unwrap_or(0);
                    // S_OK = yes, S_FALSE = no; both count as success, so compare with S_OK.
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
                    if self.sessions.iter().any(|s| s.pid == pid && s.name == name) {
                        continue;
                    }
                    self.sessions.push(SessionRow { pid, name, icon, vol, muted, simple });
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
                    // SAFETY: no context is given, as Windows allows.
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
        Canvas::with_cached(pw, ph, self.scale, |c| {
            self.paint_inner(c);
            c.blit_told(hdc, &self.hits, |h| Some(self.role(h)));
        });
    }

    fn paint_inner(&mut self, c: &Canvas) {
        c.set_mica(true);
        c.backdrop(self.dark);
        let mut hits: Vec<(Rect, Hit)> = Vec::new();

        let dark = self.dark;
        let text = if dark { rgba(245, 245, 248, 1.0) } else { rgba(24, 24, 28, 1.0) };
        let sub = if dark { rgba(168, 172, 182, 1.0) } else { rgba(96, 100, 110, 1.0) };
        let card = if dark { rgba(255, 255, 255, 0.055) } else { rgba(255, 255, 255, 0.84) };
        let border = if dark { rgba(255, 255, 255, 0.08) } else { rgba(0, 0, 0, 0.08) };
        let btn_bg = if dark { rgba(255, 255, 255, 0.08) } else { rgba(255, 255, 255, 0.90) };
        let btn_hov = if dark { rgba(255, 255, 255, 0.14) } else { rgba(238, 238, 244, 0.98) };
        let track = if dark { rgba(255, 255, 255, 0.14) } else { rgba(0, 0, 0, 0.14) };

        let f_h1 = Font::new("Segoe UI Variable Display", 17.5, 600, false, self.scale);
        let f_sec = Font::new("Segoe UI Variable Text", 13.0, 600, false, self.scale);
        let f_body = Font::new("Segoe UI Variable Text", 13.0, 500, false, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 12.0, 600, true, self.scale);
        let f_ico = Font::new("Segoe Fluent Icons", 15.0, 400, true, self.scale);
        let f_arrow = Font::new("Segoe Fluent Icons", 8.0, 400, true, self.scale);

        chrome::draw_titlebar(
            c,
            self.hwnd,
            self.w,
            self.scale,
            dark,
            self.accent,
            Some("\u{E767}"),
            "Volume Mixer",
            self.cap_hot,
        );

        let pad = 18.0;
        let hdr_y = 44.0f32;
        c.text("Output & apps", &f_h1, Rect { left: pad, top: hdr_y, right: self.w - 280.0, bottom: hdr_y + 28.0 }, text);

        // Refresh + Reset + Per-App Audio Routing buttons (`71-4`)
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

        // Master output device card
        let mr = Rect { left: pad, top: 82.0, right: self.w - pad, bottom: 174.0 };
        chrome::draw_card(c, mr, 12.0, dark, card, border);
        c.text("System", &f_sec, Rect { left: mr.left + 14.0, top: mr.top + 11.0, right: mr.left + 120.0, bottom: mr.top + 29.0 }, text);
        // The name of a device with an arrow; a click offers the others.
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
        device(&mut hits, &self.device_name, mr.left + 14.0, mr.top + 28.0, Hit::OutputDevice);
        let mpct = format!("{}%", (self.master_vol * 100.0).round() as i32);
        let mpw = c.text_w(&mpct, &f_sec) + 6.0;
        c.text(&mpct, &f_sec, Rect { left: mr.right - 14.0 - mpw, top: mr.top + 59.0, right: mr.right - 14.0, bottom: mr.top + 79.0 }, text);

        let mm_r = Rect { left: mr.left + 14.0, top: mr.top + 55.0, right: mr.left + 44.0, bottom: mr.top + 83.0 };
        let mmi = hits.len();
        c.fill(mm_r, 7.0, if self.hover == Some(mmi) { btn_hov } else { btn_bg });
        c.text(if self.master_muted { "\u{E74F}" } else { "\u{E767}" }, &f_ico, mm_r, if self.master_muted { rgba(224, 82, 82, 1.0) } else { text });
        hits.push((mm_r, Hit::MasterMute));

        draw_slider(&mut hits, Rect { left: mr.left + 56.0, top: mr.top + 57.0, right: mr.right - 64.0, bottom: mr.top + 81.0 }, self.master_vol, self.master_muted, Hit::MasterSlider);

        // The microphone, when there is one
        if let Some(m) = &self.mic {
            let r = Rect { left: pad, top: 182.0, right: self.w - pad, bottom: 182.0 + MIC_H - 8.0 };
            chrome::draw_card(c, r, 12.0, dark, card, border);
            let title = "Microphone";
            let tw = c.text_w(&crate::lang::tr(title), &f_sec) + 14.0;
            c.text(title, &f_sec, Rect { left: r.left + 14.0, top: r.top + 9.0, right: r.left + 14.0 + tw, bottom: r.top + 27.0 }, text);
            device(&mut hits, &m.name, r.left + 14.0 + tw, r.top + 8.0, Hit::InputDevice);
            let pct = format!("{}%", (m.level * 100.0).round() as i32);
            let pw = c.text_w(&pct, &f_sec) + 6.0;
            c.text(&pct, &f_sec, Rect { left: r.right - 14.0 - pw, top: r.top + 33.0, right: r.right - 14.0, bottom: r.top + 53.0 }, text);
            let b = Rect { left: r.left + 14.0, top: r.top + 30.0, right: r.left + 44.0, bottom: r.top + 57.0 };
            c.fill(b, 7.0, if self.hover == Some(hits.len()) { btn_hov } else { btn_bg });
            c.text(if m.muted { "\u{EC54}" } else { "\u{E720}" }, &f_ico, b, if m.muted { rgba(224, 82, 82, 1.0) } else { text });
            hits.push((b, Hit::MicMute));
            draw_slider(&mut hits, Rect { left: r.left + 56.0, top: r.top + 31.0, right: r.right - 64.0, bottom: r.top + 55.0 }, m.level, m.muted, Hit::MicSlider);
        }

        // Apps section
        let apps_top = self.apps_top();
        c.text("Apps", &f_sec, Rect { left: pad, top: apps_top - 26.0, right: self.w - pad, bottom: apps_top - 4.0 }, sub);
        let list_r = Rect { left: pad, top: apps_top, right: self.w - pad, bottom: self.h - 16.0 };
        chrome::draw_card(c, list_r, 12.0, dark, card, border);
        c.set_clip(Some(list_r));

        if self.sessions.is_empty() {
            c.text("No active audio apps right now. Play audio in any app and click Refresh.", &f_sub, Rect { left: list_r.left + 16.0, top: list_r.top + 20.0, right: list_r.right - 16.0, bottom: list_r.top + 44.0 }, sub);
        } else {
            let mut y = list_r.top + 8.0 - c.glide(1, self.scroll);
            for (i, s) in self.sessions.iter().enumerate() {
                let rr = Rect { left: list_r.left + 10.0, top: y, right: list_r.right - 10.0, bottom: y + 60.0 };
                if rr.bottom >= list_r.top && rr.top <= list_r.bottom {
                    if let Some(ic) = s.icon {
                        c.icon(ic, rr.left + 2.0, rr.top + 17.0, 26.0);
                    } else {
                        c.text(if s.pid == 0 || s.name == "System Sounds" { "\u{E7F5}" } else { "\u{E8D6}" }, &f_ico, Rect { left: rr.left + 4.0, top: rr.top + 16.0, right: rr.left + 28.0, bottom: rr.top + 42.0 }, sub);
                    }
                    c.text(&s.name, &f_body, Rect { left: rr.left + 36.0, top: rr.top + 6.0, right: rr.right - 60.0, bottom: rr.top + 24.0 }, text);
                    let pct = format!("{}%", (s.vol * 100.0).round() as i32);
                    let pw = c.text_w(&pct, &f_sub) + 6.0;
                    c.text(&pct, &f_sub, Rect { left: rr.right - 6.0 - pw, top: rr.top + 30.0, right: rr.right - 6.0, bottom: rr.top + 50.0 }, sub);

                    let am_r = Rect { left: rr.left + 36.0, top: rr.top + 26.0, right: rr.left + 64.0, bottom: rr.top + 52.0 };
                    let ami = hits.len();
                    c.fill(am_r, 6.0, if self.hover == Some(ami) { btn_hov } else { btn_bg });
                    c.text(if s.muted { "\u{E74F}" } else { "\u{E767}" }, &f_ico, am_r, if s.muted { rgba(224, 82, 82, 1.0) } else { text });
                    hits.push((am_r, Hit::AppMute(i)));

                    draw_slider(&mut hits, Rect { left: rr.left + 74.0, top: rr.top + 28.0, right: rr.right - 52.0, bottom: rr.top + 50.0 }, s.vol, s.muted, Hit::AppSlider(i));
                }
                y += 64.0;
            }
        }
        c.set_clip(None);

        self.hits = hits;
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
    // SAFETY: the menu is made and destroyed here; the names live for the calls.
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
        // SAFETY: a window of ours.
        let _ = unsafe { InvalidateRect(Some(h), None, false) };
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_GETMINMAXINFO {
        crate::app_frame::keep_min_size(h, lp, 420.0, 430.0);
        return LRESULT(0);
    }
    // Windows can send a message while an earlier one is still using the state (a resize that repaints a
    // child, for example). It gets the default handling instead of ending the app.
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
                Canvas::release_cached_and_trim();
                return LRESULT(0);
            }
            let pw = (lp.0 & 0xFFFF) as u16 as f32;
            let ph = ((lp.0 >> 16) & 0xFFFF) as u16 as f32;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.w = (pw / st.scale).max(1.0);
                    st.h = (ph / st.scale).max(1.0);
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
                            // Nothing changed: nothing to draw.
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
                    let max_s = (st.sessions.len() as f32 * 64.0 - (st.h - st.apps_top() - 30.0)).max(0.0);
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
            // A menu runs messages of its own, so it opens after the state is free again.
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
                                // Official Windows per-app audio output/input routing page (`71-4`).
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
        mic: None,
        sessions: Vec::new(),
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
