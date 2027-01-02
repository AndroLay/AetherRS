//! AetherRS Camera (`aethercam.exe`), laid out like the Windows 11 Camera app:
//! - the live preview fills the window (letterboxed on black);
//! - Settings and Photo timer buttons float at the top left;
//! - a column on the right holds Change camera, the Photo/Video mode pill, the shutter, and the last capture.
//!
//! Capture uses Media Foundation (`MFEnumDeviceSources` + `IMFSourceReader`, RGB32). Photos are saved as JPEG and
//! videos as H.264 MP4 (`IMFSinkWriter`, video only) in `Pictures\Camera Roll`, named like Windows does
//! (`WIN_20261128_14_05_09_Pro.jpg`). `--no-hw` starts without opening a camera (for tests).

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::PathBuf;
use std::time::Instant;

use windows::core::{Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{GENERIC_WRITE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM, E_ACCESSDENIED};
use windows::Win32::Graphics::Gdi::{BeginPaint, ClientToScreen, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR, GUID_WICPixelFormat32bppBGR,
    IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_SPACE, VK_UP};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

use aether_core::uia::Role;
use crate::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, menu_theme, restore_window, save_window, settings_msg, want_dark};
use crate::wide::{pcw, to_wide_z};

const CLASS: &str = "AetherRSCamera";
const TIMER_FRAME: usize = 1;
const TIMER_COUNT: usize = 2;
/// Photo timer choices in seconds (0 = off), as in the Windows Camera app.
const DELAYS: [u32; 4] = [0, 2, 5, 10];

const M_GRID: usize = 1;
const M_MIRROR: usize = 2;
const M_ROLL: usize = 3;
const M_CAM: usize = 100;

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn rect(l: f32, t: f32, r: f32, b: f32) -> Rect {
    Rect { left: l, top: t, right: r, bottom: b }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Shutter,
    /// Previous / next mode in the carousel (chevrons), or a mode icon next to the shutter.
    ModeUp,
    ModeDown,
    ModeIcon(usize),
    Zoom,
    ZoomBar,
    Switch,
    Settings,
    Timer,
    Thumb,
    Retry,
    Privacy,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Photo,
    Video,
}

/// Carousel order, top to bottom, as in the Windows Camera app.
const MODES: [Mode; 2] = [Mode::Video, Mode::Photo];

fn mode_glyph(m: Mode) -> &'static str {
    match m {
        Mode::Photo => "\u{E722}",
        Mode::Video => "\u{E714}",
    }
}

/// Windows accent color (DWM), lightened for dark surfaces like WinUI's accent fill in dark mode.
fn accent() -> Color {
    let (r, g, b) = crate::app_frame::adaptive_accent(crate::app_frame::want_dark());
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 }
}

struct FrameBuf {
    w: i32,
    h: i32,
    px: Vec<u32>,
}

struct Recorder {
    writer: IMFSinkWriter,
    stream: u32,
    w: i32,
    h: i32,
    start: Instant,
    last_t: i64,
    path: PathBuf,
}

struct AppState {
    hwnd: HWND,
    dark: bool,
    scale: f32,
    w: f32,
    h: f32,
    cam_names: Vec<String>,
    cam_idx: usize,
    reader: Option<IMFSourceReader>,
    frame: Option<FrameBuf>,
    mirror: bool,
    grid: bool,
    mode: Mode,
    delay_idx: usize,
    /// Digital zoom (1x to 4x, Photo mode) and whether its slider flyout is open.
    zoom: f32,
    zoom_open: bool,
    /// Seconds left on the photo timer.
    countdown: Option<u32>,
    rec: Option<Recorder>,
    /// Last capture: a small copy for the thumbnail, and the file it was saved to.
    last: Option<(FrameBuf, PathBuf)>,
    flash: Option<Instant>,
    /// Error shown instead of the preview (title, body).
    error: Option<(String, String)>,
    /// The error is Windows privacy (E_ACCESSDENIED): the card offers the settings page.
    privacy_block: bool,
    toast: Option<(String, Instant)>,
    no_hw: bool,
    /// `--test-frame`: a synthetic still preview instead of a camera (tests and screenshots).
    test_frame: bool,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    hits: Vec<(Rect, Hit)>,
    tracking: bool,
    msg_settings: u32,
    /// The camera was released because the window was minimized; reopen it on restore.
    resume_cam: bool,
}

thread_local! {
    static STATE: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut AppState) -> R) -> Option<R> {
    STATE.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(|b| f(b))))
}

fn enum_video_devices() -> Vec<(String, IMFActivate)> {
    let mut out = Vec::new();
    let mut attrs = None;
    // SAFETY: Media Foundation enumeration; the returned array and strings are freed here.
    unsafe {
        if MFCreateAttributes(&mut attrs, 1).is_err() {
            return out;
        }
        let Some(attrs) = attrs else { return out };
        if attrs.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID).is_err() {
            return out;
        }
        let mut ptr: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count = 0u32;
        if MFEnumDeviceSources(&attrs, &mut ptr, &mut count).is_err() || ptr.is_null() {
            return out;
        }
        let slice = std::slice::from_raw_parts_mut(ptr, count as usize);
        for slot in slice.iter_mut() {
            if let Some(act) = slot.take() {
                let mut pw = PWSTR::null();
                let mut len = 0u32;
                let name = if act.GetAllocatedString(&MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, &mut pw, &mut len).is_ok() && !pw.0.is_null() {
                    let s = String::from_utf16_lossy(std::slice::from_raw_parts(pw.0, len as usize));
                    CoTaskMemFree(Some(pw.0 as *const c_void));
                    s
                } else {
                    format!("Camera {}", out.len() + 1)
                };
                out.push((name, act));
            }
        }
        CoTaskMemFree(Some(ptr as *const c_void));
    }
    out
}

fn open_reader(act: &IMFActivate) -> windows::core::Result<(IMFSourceReader, i32, i32)> {
    // SAFETY: Media Foundation objects created and used on the UI thread.
    unsafe {
        let src: IMFMediaSource = act.ActivateObject()?;
        let mut attrs = None;
        let _ = MFCreateAttributes(&mut attrs, 1);
        if let Some(a) = &attrs {
            let _ = a.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
        }
        let reader = MFCreateSourceReaderFromMediaSource(&src, attrs.as_ref())?;
        let mt = MFCreateMediaType()?;
        let _ = mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
        let _ = mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32);
        reader.SetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, None, &mt)?;
        let cur = reader.GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)?;
        let sz = cur.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or((640 << 32) | 480);
        let w = (sz >> 32) as i32;
        let h = (sz & 0xFFFF_FFFF) as i32;
        Ok((reader, w.max(160), h.max(120)))
    }
}

/// Open device `idx` and redraw. The RefCell borrow is released while COM runs.
fn reopen(idx: usize) {
    if let Some(idx) = with(|s| s.begin_open(idx)).flatten() {
        let opened = open_device(idx);
        with(|s| s.apply_open(opened));
    }
    with(|s| s.redraw());
}

/// Outcome of opening a device. Built without touching AppState so no RefCell borrow is held across COM.
enum Opened {
    NoDevices,
    Failed { names: Vec<String>, idx: usize, denied: bool },
    Ready { names: Vec<String>, idx: usize, reader: IMFSourceReader, w: i32, h: i32 },
}

fn open_device(idx: usize) -> Opened {
    let devs = enum_video_devices();
    if devs.is_empty() {
        return Opened::NoDevices;
    }
    let names: Vec<String> = devs.iter().map(|(n, _)| n.clone()).collect();
    let idx = idx % devs.len();
    match open_reader(&devs[idx].1) {
        Ok((reader, w, h)) => Opened::Ready { names, idx, reader, w, h },
        // Windows privacy settings refuse desktop apps with E_ACCESSDENIED.
        Err(e) => Opened::Failed { names, idx, denied: e.code() == E_ACCESSDENIED },
    }
}

fn camera_roll_dir() -> PathBuf {
    aether_core::folders::pictures().unwrap_or_else(|| PathBuf::from(r"C:\Users\Public\Pictures")).join("Camera Roll")
}

/// `WIN_20261128_14_05_09_Pro.<ext>`, the Windows Camera naming.
fn capture_path(ext: &str) -> PathBuf {
    let dir = camera_roll_dir();
    let _ = std::fs::create_dir_all(&dir);
    // SAFETY: plain call.
    let t = unsafe { GetLocalTime() };
    let base = format!("WIN_{:04}{:02}{:02}_{:02}_{:02}_{:02}_Pro", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    let mut p = dir.join(format!("{base}.{ext}"));
    let mut n = 1;
    while p.exists() {
        p = dir.join(format!("{base} ({n}).{ext}"));
        n += 1;
    }
    p
}

fn save_jpeg(path: &PathBuf, f: &FrameBuf) -> bool {
    // SAFETY: WIC objects used on this thread; the pixel slice lives for the calls.
    unsafe {
        let Ok(wic) = CoCreateInstance::<_, IWICImagingFactory>(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) else { return false };
        let raw = std::slice::from_raw_parts(f.px.as_ptr() as *const u8, f.px.len() * 4);
        let Ok(bmp) = wic.CreateBitmapFromMemory(f.w as u32, f.h as u32, &GUID_WICPixelFormat32bppBGR, (f.w * 4) as u32, raw) else { return false };
        let Ok(stream) = wic.CreateStream() else { return false };
        let pw = to_wide_z(&path.to_string_lossy());
        if stream.InitializeFromFilename(pcw(&pw), GENERIC_WRITE.0).is_err() {
            return false;
        }
        let Ok(enc) = wic.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null()) else { return false };
        if enc.Initialize(&stream, WICBitmapEncoderNoCache).is_err() {
            return false;
        }
        let mut frame = None;
        if enc.CreateNewFrame(&mut frame, std::ptr::null_mut()).is_err() {
            return false;
        }
        let Some(frame) = frame else { return false };
        if frame.Initialize(None).is_err() || frame.SetSize(f.w as u32, f.h as u32).is_err() {
            return false;
        }
        let mut fmt = GUID_WICPixelFormat24bppBGR;
        let _ = frame.SetPixelFormat(&mut fmt);
        if frame.WriteSource(&bmp, std::ptr::null()).is_err() || frame.Commit().is_err() {
            return false;
        }
        enc.Commit().is_ok()
    }
}

/// The middle 1/`zoom` of the frame (digital zoom), at its native resolution.
fn crop_center(f: &FrameBuf, zoom: f32) -> FrameBuf {
    let w = ((f.w as f32 / zoom) as i32).max(2) & !1;
    let h = ((f.h as f32 / zoom) as i32).max(2) & !1;
    let (x0, y0) = ((f.w - w) / 2, (f.h - h) / 2);
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        let s = ((y0 + y) * f.w + x0) as usize;
        px.extend_from_slice(&f.px[s..s + w as usize]);
    }
    FrameBuf { w, h, px }
}

/// Flip a frame horizontally (matching mirrored preview).
fn flip_h(f: &FrameBuf) -> FrameBuf {
    let mut px = vec![0u32; (f.w * f.h) as usize];
    for y in 0..f.h as usize {
        let row = y * f.w as usize;
        for x in 0..f.w as usize {
            px[row + (f.w as usize - 1 - x)] = f.px[row + x];
        }
    }
    FrameBuf { w: f.w, h: f.h, px }
}

/// Nearest-neighbour copy at most `max` pixels on the long side (thumbnail).
fn shrink(f: &FrameBuf, max: i32) -> FrameBuf {
    let k = (max as f32 / f.w.max(f.h) as f32).min(1.0);
    let (w, h) = (((f.w as f32 * k) as i32).max(1), ((f.h as f32 * k) as i32).max(1));
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        let sy = (y * f.h / h) as usize;
        for x in 0..w {
            px.push(f.px[sy * f.w as usize + (x * f.w / w) as usize]);
        }
    }
    FrameBuf { w, h, px }
}

impl Recorder {
    fn start(path: PathBuf, w: i32, h: i32) -> Option<Recorder> {
        let (w, h) = (w & !1, h & !1);
        let url = HSTRING::from(path.to_string_lossy().as_ref());
        // SAFETY: Media Foundation sink writer created and used on the UI thread.
        unsafe {
            let writer = MFCreateSinkWriterFromURL(&url, None, None).ok()?;
            let size = ((w as u64) << 32) | h as u64;
            let out = MFCreateMediaType().ok()?;
            out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).ok()?;
            out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264).ok()?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, 8_000_000).ok()?;
            out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).ok()?;
            out.SetUINT64(&MF_MT_FRAME_SIZE, size).ok()?;
            out.SetUINT64(&MF_MT_FRAME_RATE, (30u64 << 32) | 1).ok()?;
            out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1).ok()?;
            let stream = writer.AddStream(&out).ok()?;
            let inp = MFCreateMediaType().ok()?;
            inp.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).ok()?;
            inp.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).ok()?;
            inp.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).ok()?;
            inp.SetUINT32(&MF_MT_DEFAULT_STRIDE, (w * 4) as u32).ok()?;
            inp.SetUINT64(&MF_MT_FRAME_SIZE, size).ok()?;
            inp.SetUINT64(&MF_MT_FRAME_RATE, (30u64 << 32) | 1).ok()?;
            inp.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1).ok()?;
            writer.SetInputMediaType(stream, &inp, None).ok()?;
            writer.BeginWriting().ok()?;
            Some(Recorder { writer, stream, w, h, start: Instant::now(), last_t: 0, path })
        }
    }

    fn write(&mut self, f: &FrameBuf, mirror: bool, zoom: f32) {
        let (w, h) = (self.w, self.h);
        let len = (w * h * 4) as u32;
        let z = zoom.clamp(1.0, 4.0);
        let (zw, zh) = (((f.w as f32 / z) as i32).max(2), ((f.h as f32 / z) as i32).max(2));
        let (x0, y0) = ((f.w - zw) / 2, (f.h - zh) / 2);
        // SAFETY: the buffer is locked for the copy of `h` rows of `w` pixels.
        unsafe {
            let Ok(buf) = MFCreateMemoryBuffer(len) else { return };
            let mut p: *mut u8 = std::ptr::null_mut();
            if buf.Lock(&mut p, None, None).is_err() || p.is_null() {
                return;
            }
            let dst = std::slice::from_raw_parts_mut(p as *mut u32, (w * h) as usize);
            for y in 0..h as usize {
                let sy = (y0 + (y as i32 * zh / h)).clamp(0, f.h - 1) as usize;
                let srow = sy * f.w as usize;
                let drow = y * w as usize;
                if z <= 1.01 && !mirror && w <= f.w {
                    dst[drow..drow + w as usize].copy_from_slice(&f.px[srow..srow + w as usize]);
                } else {
                    for x in 0..w as usize {
                        let sx_unflipped = (x0 + (x as i32 * zw / w)).clamp(0, f.w - 1) as usize;
                        let sx = if mirror { (f.w as usize - 1) - sx_unflipped } else { sx_unflipped };
                        dst[drow + x] = f.px[srow + sx];
                    }
                }
            }
            let _ = buf.Unlock();
            let _ = buf.SetCurrentLength(len);
            let Ok(sample) = MFCreateSample() else { return };
            let _ = sample.AddBuffer(&buf);
            let t = (self.start.elapsed().as_nanos() / 100) as i64;
            let dur = if self.last_t == 0 {
                333_333
            } else {
                (t - self.last_t).clamp(100_000, 1_000_000)
            };
            self.last_t = t;
            let _ = sample.SetSampleTime(t);
            let _ = sample.SetSampleDuration(dur);
            let _ = self.writer.WriteSample(self.stream, &sample);
        }
    }

    fn finish(self) -> PathBuf {
        // SAFETY: completes the file.
        unsafe {
            let _ = self.writer.Finalize();
        }
        self.path
    }
}

impl AppState {
    fn redraw(&self) {
        // SAFETY: window owned by this thread.
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn say(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Instant::now()));
        self.redraw();
    }

    fn open_camera(&mut self, idx: usize) {
        if let Some(idx) = self.begin_open(idx) {
            let opened = open_device(idx);
            self.apply_open(opened);
        }
    }

    /// Reset the preview before opening. Returns the device to open over COM, if any;
    /// the test and no-camera paths finish here.
    fn begin_open(&mut self, idx: usize) -> Option<usize> {
        self.stop_recording();
        self.reader = None;
        self.frame = None;
        self.error = None;
        self.privacy_block = false;
        if self.test_frame {
            // Sky-to-floor gradient with a mid-grey subject; 16:9 like most webcams.
            let (w, h) = (1280, 720);
            let mut px = Vec::with_capacity((w * h) as usize);
            for y in 0..h {
                for x in 0..w {
                    let dx = (x - w / 2) as f32 / 180.0;
                    let dy = (y - h / 2) as f32 / 220.0;
                    let v = if dx * dx + dy * dy < 1.0 {
                        0x00A0_8C78
                    } else {
                        let t = y as u32 * 255 / h as u32;
                        (((60 + t / 3) << 16) | ((70 + t / 4) << 8) | (90 - t / 4)) as u32
                    };
                    px.push(0xFF00_0000 | v);
                }
            }
            self.frame = Some(FrameBuf { w, h, px });
            self.cam_names = vec!["Front camera".into(), "Rear camera".into()];
            return None;
        }
        if self.no_hw {
            self.error = Some(("Camera is off".into(), "The preview was started without a camera (--no-hw).".into()));
            return None;
        }
        Some(idx)
    }

    /// Store the result of `open_device`. Runs under the borrow, so it must not call COM.
    fn apply_open(&mut self, opened: Opened) {
        match opened {
            Opened::NoDevices => {
                self.cam_names.clear();
                self.error = Some((
                    "We can't find your camera".into(),
                    "Check that it's connected and installed properly, that it isn't being blocked by antivirus software, and that your camera drivers are up-to-date.\n\nIf you need it, here's the error code: 0xA00F4244 <NoCamerasAreAttached>".into(),
                ));
            }
            Opened::Failed { names, idx, denied } => {
                self.cam_names = names;
                self.cam_idx = idx;
                self.privacy_block = denied;
                self.error = Some(if denied {
                    (
                        "Camera access is turned off".into(),
                        "Windows privacy settings block camera access for desktop apps. Turn on \"Let desktop apps access your camera\", then try again.\n\nIf you need it, here's the error code: 0x80070005 <E_ACCESSDENIED>".into(),
                    )
                } else {
                    (
                        "Close other apps".into(),
                        "It looks like another app is using the camera already, or Windows privacy settings block camera access for desktop apps.\n\nIf you need it, here's the error code: 0xA00F4243 <CameraReservedByAnotherApp>".into(),
                    )
                });
            }
            Opened::Ready { names, idx, reader, w, h } => {
                self.cam_names = names;
                self.cam_idx = idx;
                self.reader = Some(reader);
                self.frame = Some(FrameBuf { w, h, px: vec![0xFF00_0000; (w * h) as usize] });
            }
        }
    }

    fn pull_frame(&mut self) {
        let Some(reader) = &self.reader else { return };
        let Some(fbuf) = self.frame.as_mut() else { return };
        let mut flags = 0u32;
        let mut sample = None;
        // SAFETY: synchronous read of one sample; the buffer is unlocked after copying.
        unsafe {
            if reader.ReadSample(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0, None, Some(&mut flags), None, Some(&mut sample)).is_err() {
                return;
            }
            let Some(sample) = sample else { return };
            let Ok(buf) = sample.ConvertToContiguousBuffer() else { return };
            let w = fbuf.w as usize;
            let h = fbuf.h as usize;
            // Prefer IMF2DBuffer::Lock2D so drivers with padded or negative (bottom-up) stride render cleanly.
            let mut copied_2d = false;
            if let Ok(b2d) = buf.cast::<IMF2DBuffer>() {
                let mut scan0: *mut u8 = std::ptr::null_mut();
                let mut pitch: i32 = 0;
                if b2d.Lock2D(&mut scan0, &mut pitch).is_ok() && !scan0.is_null() && pitch.unsigned_abs() as usize >= w * 4 {
                    for y in 0..h {
                        let row_ptr = scan0.offset(y as isize * pitch as isize) as *const u32;
                        let src_row = std::slice::from_raw_parts(row_ptr, w);
                        let dst_row = &mut fbuf.px[y * w..(y + 1) * w];
                        for (d, &s) in dst_row.iter_mut().zip(src_row.iter()) {
                            *d = s | 0xFF00_0000;
                        }
                    }
                    let _ = b2d.Unlock2D();
                    copied_2d = true;
                }
            }
            if !copied_2d {
                let mut ptr: *mut u8 = std::ptr::null_mut();
                let mut cur_len = 0u32;
                if buf.Lock(&mut ptr, None, Some(&mut cur_len)).is_ok() && !ptr.is_null() {
                    let n = w * h;
                    if cur_len as usize >= n * 4 {
                        let src = std::slice::from_raw_parts(ptr as *const u32, n);
                        for (d, &s) in fbuf.px.iter_mut().zip(src.iter()) {
                            *d = s | 0xFF00_0000;
                        }
                    }
                    let _ = buf.Unlock();
                }
            }
        }
        let mirror = self.mirror;
        let zoom = self.zoom;
        if let (Some(r), Some(f)) = (&mut self.rec, &self.frame) {
            r.write(f, mirror, zoom);
        }
    }

    fn take_photo(&mut self) {
        let Some(f) = &self.frame else { return };
        let zoomed = (self.zoom > 1.0).then(|| crop_center(f, self.zoom));
        let f_z = zoomed.as_ref().unwrap_or(f);
        let mirrored = self.mirror.then(|| flip_h(f_z));
        let final_f = mirrored.as_ref().unwrap_or(f_z);
        let p = capture_path("jpg");
        if save_jpeg(&p, final_f) {
            self.last = Some((shrink(final_f, 160), p));
            self.flash = Some(Instant::now());
        } else {
            self.say("The photo couldn't be saved");
        }
        self.redraw();
    }

    fn start_recording(&mut self) {
        let Some(f) = &self.frame else { return };
        match Recorder::start(capture_path("mp4"), f.w, f.h) {
            Some(r) => {
                let thumb = shrink(f, 160);
                self.last = Some((thumb, r.path.clone()));
                self.rec = Some(r);
            }
            None => self.say("Video recording isn't available on this PC"),
        }
        self.redraw();
    }

    /// Minimized: let go of the camera so its light goes off. A recording keeps it.
    /// Returns true when the caller should stop the frame timer.
    fn suspend_capture(&mut self) -> bool {
        if self.reader.is_none() || self.rec.is_some() {
            return false;
        }
        self.reader = None;
        self.resume_cam = true;
        true
    }

    /// Restored: the device index to reopen, if a preview was running before minimizing.
    fn take_resume(&mut self) -> Option<usize> {
        std::mem::take(&mut self.resume_cam).then_some(self.cam_idx)
    }

    fn stop_recording(&mut self) {
        if let Some(r) = self.rec.take() {
            let p = r.finish();
            if let Some(l) = self.last.as_mut() {
                l.1 = p;
            }
        }
        self.redraw();
    }

    /// Shutter: photo (after the timer, if one is set), or start/stop recording.
    fn shutter(&mut self) {
        if self.frame.is_none() {
            return;
        }
        match self.mode {
            Mode::Video => {
                if self.rec.is_some() {
                    self.stop_recording();
                } else {
                    self.start_recording();
                }
            }
            Mode::Photo => {
                if self.countdown.is_some() {
                    self.countdown = None;
                    // SAFETY: window owned by this thread.
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_COUNT);
                    }
                    self.redraw();
                    return;
                }
                let d = DELAYS[self.delay_idx];
                if d == 0 {
                    self.take_photo();
                } else {
                    self.countdown = Some(d);
                    // SAFETY: window owned by this thread.
                    unsafe { SetTimer(Some(self.hwnd), TIMER_COUNT, 1000, None) };
                    self.redraw();
                }
            }
        }
    }

    fn set_mode(&mut self, m: Mode) {
        if self.rec.is_some() || self.countdown.is_some() || self.mode == m {
            return;
        }
        self.mode = m;
        self.zoom_open = false;
        self.redraw();
    }

    fn step_mode(&mut self, d: i32) {
        let i = MODES.iter().position(|m| *m == self.mode).unwrap_or(1) as i32 + d;
        if i >= 0 && (i as usize) < MODES.len() {
            self.set_mode(MODES[i as usize]);
        }
    }

    /// Zoom from a point on the zoom slider (DIP y), in 0.1x steps.
    fn zoom_at(&mut self, y: f32) {
        let a = self.preview_area();
        let ly = (a.top + a.bottom) / 2.0;
        let (t0, t1) = (ly - 70.0, ly + 66.0);
        let k = ((t1 - y) / (t1 - t0)).clamp(0.0, 1.0);
        self.zoom = (((1.0 + 3.0 * k) * 10.0).round() / 10.0).clamp(1.0, 4.0);
        self.redraw();
    }

    /// Preview area (DIP): the Windows Camera layout leaves a 48 px column on the left for camera options
    /// and an 88 px column on the right for the mode carousel and shutter.
    fn preview_area(&self) -> Rect {
        rect(48.0, 58.0, (self.w - 88.0).max(49.0), (self.h - 58.0).max(59.0))
    }

    fn paint(&mut self, hdc: windows::Win32::Graphics::Gdi::HDC) {
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        Canvas::with_cached(pw, ph, self.scale, |c| {
            self.paint_inner(c);
            // The place of the zoom reaches 8 beyond both ends of its line, which is 136 long.
            let zoom = f64::from((self.zoom - 1.0) / 3.0 * 136.0 + 8.0) / 152.0;
            c.blit_told(hdc, &self.hits, |h| Some(if *h == Hit::ZoomBar { Role::Slider(zoom, 0.0, 1.0) } else { Role::Button }));
        });
    }

    fn paint_inner(&mut self, c: &Canvas) {
        // The Windows Camera app is always dark.
        let bg = crate::canvas::tint(true, 0.0);
        c.clear(bg);
        let mut hits: Vec<(Rect, Hit)> = Vec::new();
        let white = rgba(255, 255, 255, 1.0);
        let dim = rgba(226, 230, 240, 0.78);
        let off = rgba(255, 255, 255, 0.34);
        let hot_bg = rgba(255, 255, 255, 0.13);
        let press_bg = rgba(255, 255, 255, 0.08);
        let edge_soft = rgba(255, 255, 255, 0.14);
        let edge_hot = rgba(255, 255, 255, 0.24);
        let glass_bg = rgba(22, 22, 34, 0.90);
        let acc = accent();
        let on_acc = if acc.r * 0.299 + acc.g * 0.587 + acc.b * 0.114 > 0.58 {
            rgba(16, 16, 22, 1.0)
        } else {
            white
        };
        let acc_hot = Color {
            r: (acc.r + (1.0 - acc.r) * 0.14).clamp(0.0, 1.0),
            g: (acc.g + (1.0 - acc.g) * 0.14).clamp(0.0, 1.0),
            b: (acc.b + (1.0 - acc.b) * 0.14).clamp(0.0, 1.0),
            a: 1.0,
        };
        let s = self.scale;
        let icons = Font::new("Segoe Fluent Icons", 16.0, 400, true, s);
        let icons_s = Font::new("Segoe Fluent Icons", 12.0, 400, true, s);
        let icons_shutter = Font::new("Segoe Fluent Icons", 20.0, 400, true, s);
        let icons_huge = Font::new("Segoe Fluent Icons", 40.0, 400, true, s);
        let body = Font::new("Segoe UI Variable Text", 13.5, 400, true, s);
        let btn_f = Font::new("Segoe UI Variable Text", 13.0, 600, true, s);
        let caption = Font::new("Segoe UI Variable Text", 12.0, 500, true, s);
        let mono = Font::new("Cascadia Mono", 12.5, 600, true, s);
        let badge = Font::new("Segoe UI Variable Text", 10.0, 600, true, s);
        let title = Font::new("Segoe UI Variable Display", 20.0, 600, true, s);
        let count_f = Font::new("Segoe UI Variable Display", 96.0, 600, true, s);
        let (w, h) = (self.w, self.h);
        let area = self.preview_area();
        let hover = self.hover;
        let pressed = self.pressed;
        let recording = self.rec.is_some();

        // Preview (uniform-to-fill, rounded corners), grid, or empty/error state card.
        if let Some(f) = &self.frame {
            c.image_fill(&f.px, f.w, f.h, area, self.mirror, false, true, 10.0, self.zoom);
            c.stroke(area, 10.0, rgba(255, 255, 255, 0.10), 1.0);
            if self.grid {
                let line = rgba(255, 255, 255, 0.45);
                for i in 1..3 {
                    let x = area.left + (area.right - area.left) * i as f32 / 3.0;
                    let y = area.top + (area.bottom - area.top) * i as f32 / 3.0;
                    c.line(x, area.top, x, area.bottom, line, 1.0);
                    c.line(area.left, y, area.right, y, line, 1.0);
                }
            }
        } else if let Some((t, b)) = &self.error {
            c.fill(area, 10.0, rgba(255, 255, 255, 0.025));
            c.stroke(area, 10.0, rgba(255, 255, 255, 0.08), 1.0);
            let cy = (area.top + area.bottom) / 2.0;
            let mw = (area.right - area.left - 80.0).clamp(180.0, 440.0);
            let l = (area.left + area.right - mw) / 2.0;
            let mut lines: Vec<String> = Vec::new();
            for para in b.split('\n') {
                lines.extend(wrap(c, para, &body, mw - 36.0));
            }
            let btn_h = if !self.no_hw { 52.0 } else { 0.0 };
            let total = 78.0 + 36.0 + lines.len() as f32 * 20.0 + btn_h;
            let card_r = rect(l - 24.0, cy - total / 2.0 - 22.0, l + mw + 24.0, cy + total / 2.0 + 22.0);
            crate::chrome::draw_card(c, card_r, 14.0, true, rgba(26, 26, 40, 0.92), edge_soft);
            let mut y = cy - total / 2.0;
            let mid = (area.left + area.right) / 2.0;
            c.circle(mid, y + 32.0, 32.0, rgba(255, 255, 255, 0.06));
            c.stroke(rect(mid - 32.0, y, mid + 32.0, y + 64.0), 32.0, edge_soft, 1.0);
            c.text("\u{E722}", &icons_huge, rect(l, y + 4.0, l + mw, y + 60.0), dim);
            y += 76.0;
            c.text(t, &title, rect(l, y, l + mw, y + 30.0), white);
            y += 36.0;
            for ln in lines {
                c.text(&ln, &body, rect(l, y, l + mw, y + 20.0), dim);
                y += 20.0;
            }
            if !self.no_hw {
                y += 18.0;
                let rr = if self.privacy_block {
                    rect(mid + 6.0, y, mid + 148.0, y + 34.0)
                } else {
                    rect(mid - 68.0, y, mid + 68.0, y + 34.0)
                };
                if self.privacy_block {
                    let sr = rect(mid - 148.0, y, mid - 6.0, y + 34.0);
                    let s_hov = hover == Some(Hit::Privacy);
                    let s_prs = pressed == Some(Hit::Privacy);
                    c.fill(sr, 7.0, if s_prs { press_bg } else if s_hov { hot_bg } else { rgba(255, 255, 255, 0.07) });
                    c.stroke(sr, 7.0, if s_hov || s_prs { edge_hot } else { edge_soft }, 1.0);
                    c.text("Privacy settings", &btn_f, sr, white);
                    hits.push((sr, Hit::Privacy));
                }
                let r_hov = hover == Some(Hit::Retry);
                let r_prs = pressed == Some(Hit::Retry);
                let r_bg = if r_prs {
                    Color { r: acc.r * 0.85, g: acc.g * 0.85, b: acc.b * 0.85, a: 1.0 }
                } else if r_hov {
                    acc_hot
                } else {
                    acc
                };
                c.fill(rr, 7.0, r_bg);
                c.stroke(rr, 7.0, Color { a: if r_hov { 0.30 } else { 0.16 }, ..on_acc }, 1.0);
                c.text("Try again", &btn_f, rr, on_acc);
                hits.push((rr, Hit::Retry));
            }
        } else {
            c.fill(area, 10.0, rgba(255, 255, 255, 0.025));
            c.stroke(area, 10.0, rgba(255, 255, 255, 0.08), 1.0);
            let mid_x = (area.left + area.right) / 2.0;
            let mid_y = (area.top + area.bottom) / 2.0;
            let card_r = rect(mid_x - 132.0, mid_y - 54.0, mid_x + 132.0, mid_y + 54.0);
            crate::chrome::draw_card(c, card_r, 12.0, true, rgba(26, 26, 40, 0.90), edge_soft);
            c.circle(mid_x, mid_y - 14.0, 20.0, Color { a: 0.18, ..acc });
            c.text("\u{E722}", &icons_shutter, rect(mid_x - 20.0, mid_y - 34.0, mid_x + 20.0, mid_y + 6.0), acc);
            c.text("Starting camera\u{2026}", &caption, rect(card_r.left + 12.0, mid_y + 16.0, card_r.right - 12.0, mid_y + 38.0), dim);
        }

        // Capture flash over the preview.
        if let Some(t) = self.flash {
            let ms = t.elapsed().as_millis() as f32;
            if ms < 220.0 {
                c.fill(area, 10.0, rgba(255, 255, 255, 0.85 * (1.0 - ms / 220.0)));
            } else {
                self.flash = None;
            }
        }

        // Top-bar status indicator pill (centered above preview).
        {
            let (dot_col, status_txt) = if let Some(r) = &self.rec {
                let secs = r.start.elapsed().as_secs();
                (rgba(232, 17, 35, 1.0), format!("REC  {:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60))
            } else if self.frame.is_some() {
                let dev = self.cam_names.get(self.cam_idx).map(|s| s.as_str()).unwrap_or("Camera");
                let mode_s = if self.mode == Mode::Photo { "Photo" } else { "Video" };
                let label = if dev.len() > 26 { format!("{mode_s}  \u{00B7}  Live") } else { format!("{dev}  \u{00B7}  {mode_s}") };
                (rgba(38, 212, 126, 1.0), label)
            } else if self.error.is_some() {
                (rgba(242, 172, 62, 1.0), "Camera unavailable".to_string())
            } else {
                (acc, "Connecting\u{2026}".to_string())
            };
            let st_font = if self.rec.is_some() { &mono } else { &caption };
            let sw = (c.text_w(&status_txt, st_font) + 34.0).min((area.right - area.left).max(120.0));
            let mid_x = (area.left + area.right) / 2.0;
            let sp = rect(mid_x - sw / 2.0, 14.0, mid_x + sw / 2.0, 42.0);
            c.fill(sp, 14.0, glass_bg);
            c.stroke(sp, 14.0, if recording { rgba(232, 17, 35, 0.55) } else { edge_soft }, 1.0);
            c.circle(sp.left + 13.0, (sp.top + sp.bottom) / 2.0, 4.0, dot_col);
            c.text(&status_txt, st_font, rect(sp.left + 22.0, sp.top, sp.right - 10.0, sp.bottom), white);
        }

        // Flat icon button (Obsidian subtle button): transparent at rest, crisp glass pill on hover/press.
        let icon_btn = |hits: &mut Vec<(Rect, Hit)>, cx: f32, cy: f32, g: &str, hit: Hit, enabled: bool| {
            let r = rect(cx - 18.0, cy - 16.0, cx + 18.0, cy + 16.0);
            if enabled && pressed == Some(hit) {
                c.fill(r, 7.0, press_bg);
                c.stroke(r, 7.0, edge_hot, 1.0);
            } else if enabled && hover == Some(hit) {
                c.fill(r, 7.0, hot_bg);
                c.stroke(r, 7.0, edge_soft, 1.0);
            }
            c.text(g, &icons, r, if enabled { white } else { off });
            if enabled {
                hits.push((r, hit));
            }
        };

        // Top corners: Settings, Change camera.
        icon_btn(&mut hits, 24.0, 28.0, "\u{E713}", Hit::Settings, !recording);
        if self.cam_names.len() > 1 {
            icon_btn(&mut hits, w - 42.0, 28.0, "\u{E89E}", Hit::Switch, !recording);
        }

        // Left column: camera options for the current mode.
        let ly = (area.top + area.bottom) / 2.0;
        if self.mode == Mode::Photo {
            let d = DELAYS[self.delay_idx];
            icon_btn(&mut hits, 24.0, ly - 20.0, "\u{E916}", Hit::Timer, self.countdown.is_none());
            if d == 0 {
                // Timer off: the stopwatch glyph struck through, as in the Camera app.
                // Canvas lines are axis-aligned only, so the diagonal is drawn as dots: a background gap, then the stroke.
                for i in 0..=28 {
                    let t = i as f32 / 28.0;
                    let (x, y) = (16.0 + 15.0 * t, ly - 28.0 + 15.0 * t);
                    c.circle(x + 1.0, y - 1.0, 0.9, bg);
                }
                for i in 0..=28 {
                    let t = i as f32 / 28.0;
                    c.circle(16.0 + 15.0 * t, ly - 28.0 + 15.0 * t, 0.65, white);
                }
            } else {
                let br = rect(30.0, ly - 32.0, 44.0, ly - 20.0);
                c.fill(br, 6.0, acc);
                c.text(&format!("{d}s"), &badge, br, on_acc);
            }
            icon_btn(&mut hits, 24.0, ly + 20.0, "\u{E8A3}", Hit::Zoom, true);
            if self.zoom > 1.01 && !self.zoom_open {
                let zr = rect(4.0, ly + 38.0, 44.0, ly + 52.0);
                c.fill(zr, 7.0, acc);
                c.text(&format!("{:.1}x", self.zoom), &badge, zr, on_acc);
            }
            if self.zoom_open {
                // Zoom flyout: vertical slider from 1x (bottom) to 4x (top).
                let fr = rect(52.0, ly - 86.0, 100.0, ly + 106.0);
                c.fill(rect(fr.left, fr.top + 3.0, fr.right, fr.bottom + 3.0), 10.0, rgba(0, 0, 0, 0.42));
                crate::chrome::draw_card(c, fr, 10.0, true, rgba(24, 24, 38, 0.96), edge_soft);
                let (t0, t1) = (fr.top + 16.0, fr.bottom - 40.0);
                let tx = (fr.left + fr.right) / 2.0;
                let k = (self.zoom - 1.0) / 3.0;
                let ty = t1 - (t1 - t0) * k;
                c.fill(rect(tx - 2.0, t0, tx + 2.0, t1), 2.0, rgba(255, 255, 255, 0.24));
                c.fill(rect(tx - 2.0, ty, tx + 2.0, t1), 2.0, acc);
                c.circle(tx, ty, 10.0, rgba(46, 46, 62, 1.0));
                c.circle(tx, ty, if hover == Some(Hit::ZoomBar) { 7.0 } else { 6.0 }, acc);
                c.text(&format!("{:.1}x", self.zoom), &mono, rect(fr.left, fr.bottom - 34.0, fr.right, fr.bottom - 10.0), white);
                hits.push((rect(fr.left, t0 - 8.0, fr.right, t1 + 8.0), Hit::ZoomBar));
            }
        }

        // Right column: mode carousel around the shutter, last capture at the bottom.
        let cx = w - 44.0;
        let cy = h / 2.0;
        let mi = MODES.iter().position(|m| *m == self.mode).unwrap_or(1);
        if !recording {
            icon_btn(&mut hits, cx, cy - 94.0, "\u{E70E}", Hit::ModeUp, mi > 0);
            if mi > 0 {
                icon_btn(&mut hits, cx, cy - 55.0, mode_glyph(MODES[mi - 1]), Hit::ModeIcon(mi - 1), true);
            }
            if mi + 1 < MODES.len() {
                icon_btn(&mut hits, cx, cy + 55.0, mode_glyph(MODES[mi + 1]), Hit::ModeIcon(mi + 1), true);
            }
            icon_btn(&mut hits, cx, cy + 94.0, "\u{E70D}", Hit::ModeDown, mi + 1 < MODES.len());
        }
        let live = self.frame.is_some();
        let sr = rect(cx - 32.0, cy - 32.0, cx + 32.0, cy + 32.0);
        // Outer shutter bezel ring for crisp contrast against dark backdrop
        c.stroke(
            sr,
            32.0,
            if recording {
                rgba(232, 17, 35, 0.85)
            } else if !live {
                rgba(255, 255, 255, 0.22)
            } else if hover == Some(Hit::Shutter) {
                white
            } else {
                rgba(255, 255, 255, 0.72)
            },
            2.0,
        );
        if recording {
            let stop_bg = if pressed == Some(Hit::Shutter) {
                rgba(166, 28, 22, 1.0)
            } else if hover == Some(Hit::Shutter) {
                rgba(224, 38, 34, 1.0)
            } else {
                rgba(204, 34, 28, 1.0)
            };
            c.circle(cx, cy, 26.0, stop_bg);
            c.fill(rect(cx - 8.5, cy - 8.5, cx + 8.5, cy + 8.5), 3.0, white);
        } else if self.mode == Mode::Video {
            let vid_bg = if !live {
                rgba(204, 34, 28, 0.34)
            } else if pressed == Some(Hit::Shutter) {
                rgba(176, 26, 22, 1.0)
            } else if hover == Some(Hit::Shutter) {
                rgba(238, 44, 38, 1.0)
            } else {
                rgba(218, 36, 30, 1.0)
            };
            c.circle(cx, cy, 26.0, vid_bg);
            c.text(mode_glyph(self.mode), &icons_shutter, sr, if live { white } else { rgba(255, 255, 255, 0.55) });
        } else {
            let fillc = if !live {
                rgba(255, 255, 255, 0.26)
            } else if pressed == Some(Hit::Shutter) {
                rgba(210, 214, 222, 1.0)
            } else if hover == Some(Hit::Shutter) {
                rgba(255, 255, 255, 1.0)
            } else {
                rgba(238, 240, 246, 1.0)
            };
            c.circle(cx, cy, 26.0, fillc);
            let g = if self.countdown.is_some() { "\u{E711}" } else { mode_glyph(self.mode) };
            c.text(g, &icons_shutter, sr, rgba(16, 18, 26, if live { 1.0 } else { 0.55 }));
        }
        if live {
            hits.push((sr, Hit::Shutter));
        }
        if let Some((t, _)) = &self.last {
            let tr = rect(cx - 24.0, h - 64.0, cx + 24.0, h - 18.0);
            c.image_fill(&t.px, t.w, t.h, tr, false, true, true, 6.0, 1.0);
            let edge = if hover == Some(Hit::Thumb) { white } else { rgba(255, 255, 255, 0.65) };
            c.stroke(tr, 6.0, edge, if hover == Some(Hit::Thumb) { 1.5 } else { 1.0 });
            hits.push((tr, Hit::Thumb));
        }

        // Bottom control bar: frosted Obsidian mode pill switcher (Photo / Video).
        if !recording {
            let mid_x = (area.left + area.right) / 2.0;
            let bar_w = 196.0f32.min((area.right - area.left).max(120.0));
            let bar = rect(mid_x - bar_w / 2.0, area.bottom + 11.0, mid_x + bar_w / 2.0, h - 11.0);
            if bar.bottom - bar.top >= 24.0 {
                let rad = ((bar.bottom - bar.top) * 0.5).min(18.0);
                c.fill(bar, rad, glass_bg);
                c.stroke(bar, rad, edge_soft, 1.0);
                let pw = (bar_w - 8.0) * 0.5;
                for (i, m) in MODES.into_iter().enumerate() {
                    let pill = rect(bar.left + 4.0 + pw * i as f32, bar.top + 3.0, bar.left + 4.0 + pw * (i + 1) as f32, bar.bottom - 3.0);
                    let active = self.mode == m;
                    let hit = Hit::ModeIcon(i);
                    let hov = hover == Some(hit);
                    let prs = pressed == Some(hit);
                    let prad = ((pill.bottom - pill.top) * 0.5).min(14.0);
                    if active {
                        c.fill(pill, prad, if hov { acc_hot } else { acc });
                        c.stroke(pill, prad, Color { a: 0.20, ..on_acc }, 1.0);
                    } else if prs {
                        c.fill(pill, prad, press_bg);
                    } else if hov {
                        c.fill(pill, prad, hot_bg);
                    }
                    let ink = if active { on_acc } else if hov { white } else { dim };
                    let label = if m == Mode::Photo { "Photo" } else { "Video" };
                    c.text(mode_glyph(m), &icons_s, rect(pill.left + 10.0, pill.top, pill.left + 28.0, pill.bottom), ink);
                    c.text(label, if active { &btn_f } else { &caption }, rect(pill.left + 24.0, pill.top, pill.right - 6.0, pill.bottom), ink);
                    hits.push((pill, hit));
                }
            }
        }

        // Recording time, bottom center of the preview.
        if let Some(r) = &self.rec {
            let secs = r.start.elapsed().as_secs();
            let label = format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60);
            let mid = (area.left + area.right) / 2.0;
            let pill = rect(mid - 56.0, area.bottom - 44.0, mid + 56.0, area.bottom - 14.0);
            c.fill(pill, 15.0, rgba(16, 16, 24, 0.82));
            c.stroke(pill, 15.0, rgba(232, 17, 35, 0.55), 1.0);
            c.circle(pill.left + 15.0, (pill.top + pill.bottom) / 2.0, 4.0, rgba(232, 17, 35, 1.0));
            c.text(&label, &mono, rect(pill.left + 22.0, pill.top, pill.right - 8.0, pill.bottom), white);
        }

        // Photo timer countdown.
        if let Some(n) = self.countdown {
            c.text(&n.to_string(), &count_f, area, white);
        }

        // Toast.
        if let Some((t, at)) = &self.toast {
            if at.elapsed().as_millis() < 2500 {
                let tw = c.text_w(t, &body) + 32.0;
                let mid = (area.left + area.right) / 2.0;
                let r = rect(mid - tw / 2.0, area.bottom - 52.0, mid + tw / 2.0, area.bottom - 18.0);
                c.fill(r, 9.0, rgba(22, 22, 34, 0.94));
                c.stroke(r, 9.0, edge_soft, 1.0);
                c.text(t, &caption, r, white);
            } else {
                self.toast = None;
            }
        }

        self.hits = hits;
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits.iter().rev().find(|(r, _)| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom).map(|(_, h)| *h)
    }
}

/// Greedy word wrap to `max` DIP.
fn wrap(c: &Canvas, s: &str, f: &Font, max: f32) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for word in s.split(' ') {
        let cand = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        if !line.is_empty() && c.text_w(&cand, f) > max {
            out.push(std::mem::take(&mut line));
            line = word.to_string();
        } else {
            line = cand;
        }
    }
    out.push(line);
    out
}

/// Windows Settings page for camera access for desktop apps.
fn open_privacy_settings() {
    let uri = HSTRING::from("ms-settings:privacy-webcam");
    // SAFETY: NUL-terminated strings that live for the call.
    unsafe {
        let _ = ShellExecuteW(None, &HSTRING::from("open"), &uri, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// Open a capture in the default (or AetherRS) app for its type.
fn open_capture(p: &PathBuf) {
    let s = p.to_string_lossy().into_owned();
    if aether_shell_core::programs::apps::open_file(&s) {
        return;
    }
    let file = HSTRING::from(s);
    // SAFETY: NUL-terminated strings that live for the call.
    unsafe {
        let _ = ShellExecuteW(None, &HSTRING::from("open"), &file, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

fn settings_menu(h: HWND, at: POINT) {
    let Some((grid, mirror, names, idx)) = with(|s| (s.grid, s.mirror, s.cam_names.clone(), s.cam_idx)) else { return };
    // SAFETY: menu created and destroyed here; TrackPopupMenu runs outside the state borrow.
    let id = unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let add = |id: usize, text: &str, checked: bool| {
            let t = HSTRING::from(text);
            let _ = crate::lang::AppendMenuW(m, MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED }, id, &t);
        };
        add(M_GRID, "Framing grid", grid);
        add(M_MIRROR, "Mirror preview", mirror);
        if !names.is_empty() {
            let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
            for (i, n) in names.iter().enumerate() {
                add(M_CAM + i, n, i == idx);
            }
        }
        let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        add(M_ROLL, "Open Camera Roll", false);
        let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, Some(0), h, None).0 as usize;
        let _ = DestroyMenu(m);
        id
    };
    match id {
        M_GRID => {
            with(|s| {
                s.grid = !s.grid;
                let _ = crate::reg::set_our_dword("CameraGrid", s.grid as u32);
                s.redraw();
            });
        }
        M_MIRROR => {
            with(|s| {
                s.mirror = !s.mirror;
                let _ = crate::reg::set_our_dword("CameraNoMirror", (!s.mirror) as u32);
                s.redraw();
            });
        }
        M_ROLL => {
            let dir = camera_roll_dir();
            let _ = std::fs::create_dir_all(&dir);
            if !aether_shell_core::links::shell_ipc::ask_shell_open(&dir.to_string_lossy()) {
                open_capture(&dir);
            }
        }
        x if x >= M_CAM => {
            reopen(x - M_CAM);
        }
        _ => {}
    }
}

fn activate(h: HWND, hit: Hit) {
    match hit {
        Hit::Settings => {
            let mut pt = POINT { x: 12, y: 56 };
            let sc = with(|s| s.scale).unwrap_or(1.0);
            pt.x = (12.0 * sc) as i32;
            pt.y = (56.0 * sc) as i32;
            // SAFETY: local point, our window.
            unsafe {
                let _ = ClientToScreen(h, &mut pt);
            }
            settings_menu(h, pt);
        }
        Hit::Timer => {
            let Some((cur, sc)) = with(|s| (s.delay_idx, s.scale)) else { return };
            let ly = with(|s| (s.preview_area().top + s.preview_area().bottom) / 2.0).unwrap_or(200.0);
            let mut pt = POINT { x: (44.0 * sc) as i32, y: ((ly - 36.0) * sc) as i32 };
            // SAFETY: menu created and destroyed here; TrackPopupMenu runs outside the state borrow.
            let id = unsafe {
                let _ = ClientToScreen(h, &mut pt);
                let Ok(m) = CreatePopupMenu() else { return };
                for (i, d) in DELAYS.iter().enumerate() {
                    let t = HSTRING::from(if *d == 0 { "Off".to_string() } else { format!("{d} seconds") });
                    let _ = crate::lang::AppendMenuW(m, MF_STRING | if i == cur { MF_CHECKED } else { MF_UNCHECKED }, i + 1, &t);
                }
                let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_LEFTBUTTON, pt.x, pt.y, Some(0), h, None).0 as usize;
                let _ = DestroyMenu(m);
                id
            };
            if id > 0 {
                with(|s| {
                    s.delay_idx = (id - 1).min(DELAYS.len() - 1);
                    let _ = crate::reg::set_our_dword("CameraTimer", s.delay_idx as u32);
                    s.redraw();
                });
            }
        }
        Hit::Privacy => open_privacy_settings(),
        Hit::Switch => {
            let n = with(|s| s.cam_idx + 1).unwrap_or(1);
            reopen(n);
        }
        Hit::Retry => {
            let cur = with(|s| s.cam_idx).unwrap_or(0);
            reopen(cur);
        }
        Hit::Thumb => {
            if let Some(p) = with(|s| s.last.as_ref().map(|l| l.1.clone())).flatten() {
                open_capture(&p);
            }
        }
        _ => {
            with(|s| match hit {
                Hit::Shutter => s.shutter(),
                Hit::ModeUp => s.step_mode(-1),
                Hit::ModeDown => s.step_mode(1),
                Hit::ModeIcon(i) => s.set_mode(MODES[i.min(MODES.len() - 1)]),
                Hit::Zoom => {
                    s.zoom_open = !s.zoom_open;
                    s.redraw();
                }
                _ => {}
            });
        }
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let settings_m = with(|s| s.msg_settings).unwrap_or(0);
    // SAFETY: called by the system on the UI thread for our window.
    unsafe {
        if settings_m != 0 && msg == settings_m {
            with(|s| {
                s.dark = want_dark();
                apply_frame(h, s.dark, false);
                black_caption(h);
                menu_theme(s.dark);
                s.redraw();
            });
            return LRESULT(0);
        }
        match msg {
            WM_ERASEBKGND => LRESULT(1),
            WM_SIZE => {
                if wp.0 == 1 {
                    // SIZE_MINIMIZED: no frames are needed while hidden.
                    Canvas::release_cached_and_trim();
                    if with(|s| s.suspend_capture()) == Some(true) {
                        let _ = KillTimer(Some(h), TIMER_FRAME);
                    }
                    return LRESULT(0);
                }
                let pw = (lp.0 & 0xFFFF) as u16 as f32;
                let ph = ((lp.0 >> 16) & 0xFFFF) as u16 as f32;
                let resume = with(|s| {
                    s.w = (pw / s.scale).max(1.0);
                    s.h = (ph / s.scale).max(1.0);
                    s.take_resume()
                })
                .flatten();
                if let Some(idx) = resume {
                    // COM runs with no RefCell borrow held; the result is stored afterwards.
                    let opened = open_device(idx);
                    let on = with(|s| {
                        s.apply_open(opened);
                        s.reader.is_some()
                    });
                    if on == Some(true) {
                        SetTimer(Some(h), TIMER_FRAME, 33, None);
                    }
                }
                with(|s| s.redraw());
                LRESULT(0)
            }
            WM_DPICHANGED => {
                with(|s| s.scale = (wp.0 & 0xFFFF) as f32 / 96.0);
                let r = &*(lp.0 as *const RECT);
                let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                LRESULT(0)
            }
            WM_GETMINMAXINFO => {
                let mi = &mut *(lp.0 as *mut MINMAXINFO);
                let s = GetDpiForWindow(h).max(96) as i32;
                mi.ptMinTrackSize = POINT { x: 500 * s / 96, y: 400 * s / 96 };
                LRESULT(0)
            }
            WM_TIMER => {
                match wp.0 {
                    TIMER_FRAME => {
                        with(|s| {
                            if s.reader.is_some() {
                                s.pull_frame();
                                s.redraw();
                            } else if s.flash.is_some() || s.toast.is_some() {
                                s.redraw();
                            }
                        });
                    }
                    TIMER_COUNT => {
                        with(|s| match s.countdown {
                            Some(n) if n > 1 => {
                                s.countdown = Some(n - 1);
                                s.redraw();
                            }
                            _ => {
                                s.countdown = None;
                                let _ = KillTimer(Some(h), TIMER_COUNT);
                                s.take_photo();
                            }
                        });
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(h, &mut ps);
                with(|s| s.paint(hdc));
                let _ = EndPaint(h, &ps);
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
                with(|s| {
                    if !s.tracking {
                        let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                        let _ = TrackMouseEvent(&mut tme);
                        s.tracking = true;
                    }
                    if s.pressed == Some(Hit::ZoomBar) {
                        s.zoom_at(py / s.scale);
                        return;
                    }
                    let hit = s.hit_at(px / s.scale, py / s.scale);
                    if hit != s.hover {
                        s.hover = hit;
                        s.redraw();
                    }
                });
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                with(|s| {
                    s.tracking = false;
                    s.hover = None;
                    s.redraw();
                });
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32 / 120.0;
                with(|s| {
                    if s.frame.is_some() {
                        s.zoom = (((s.zoom + 0.1 * delta) * 10.0).round() / 10.0).clamp(1.0, 4.0);
                        s.redraw();
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
                with(|s| {
                    let hit = s.hit_at(px / s.scale, py / s.scale);
                    s.pressed = hit;
                    if hit == Some(Hit::ZoomBar) {
                        s.zoom_at(py / s.scale);
                        let _ = SetCapture(h);
                    } else if hit != Some(Hit::Zoom) {
                        s.zoom_open = false;
                    }
                    s.redraw();
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
                let _ = ReleaseCapture();
                let hit = with(|s| {
                    let p = s.pressed.take();
                    if p == Some(Hit::ZoomBar) {
                        s.redraw();
                        return None;
                    }
                    s.redraw();
                    p.filter(|x| Some(*x) == s.hit_at(px / s.scale, py / s.scale))
                })
                .flatten();
                if let Some(hit) = hit {
                    activate(h, hit);
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                let vk = wp.0 as u16;
                match vk {
                    x if x == VK_SPACE.0 || x == VK_RETURN.0 => activate(h, Hit::Shutter),
                    x if x == VK_UP.0 => activate(h, Hit::ModeUp),
                    x if x == VK_DOWN.0 => activate(h, Hit::ModeDown),
                    x if x == VK_ESCAPE.0 => {
                        with(|s| {
                            if s.rec.is_some() {
                                s.stop_recording();
                            }
                        });
                    }
                    _ => return DefWindowProcW(h, msg, wp, lp),
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = KillTimer(Some(h), TIMER_FRAME);
                with(|s| s.stop_recording());
                save_window(h, "CameraWindow", None);
                let _ = DestroyWindow(h);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(h, msg, wp, lp),
        }
    }
}

pub fn run() -> i32 {
    // SAFETY: standard process, COM, and Media Foundation start-up on the UI thread.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = MFStartup(MF_VERSION, 0);
    }
    let test_frame = std::env::args().any(|a| a.eq_ignore_ascii_case("--test-frame"));
    let no_hw = test_frame || std::env::args().any(|a| a.eq_ignore_ascii_case("--no-hw"));
    // SAFETY: plain call.
    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(CLASS);
    let (big, small) = crate::app_frame::load_app_icons();
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: inst.into(),
        hIcon: big,
        hIconSm: small,
        // SAFETY: stock cursor.
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls_w),
        ..Default::default()
    };
    // SAFETY: the class struct is valid for the call.
    unsafe { RegisterClassExW(&wc) };
    // SAFETY: plain call.
    let scale = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96) as f32 / 96.0;
    let title_w = to_wide_z(&crate::lang::tr("Camera"));
    // SAFETY: class registered above; strings live for the call.
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (960.0 * scale).round() as i32,
            (600.0 * scale).round() as i32,
            None,
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        // SAFETY: matching shutdown of the start-up above.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
        return 1;
    };
    let dark = want_dark();
    apply_frame(hwnd, dark, false);
    black_caption(hwnd);
    menu_theme(dark);
    let mut cr = RECT::default();
    // SAFETY: our window.
    let wdpi = unsafe {
        let _ = GetClientRect(hwnd, &mut cr);
        if !no_hw {
            SetTimer(Some(hwnd), TIMER_FRAME, 33, None);
        }
        GetDpiForWindow(hwnd).max(96) as f32 / 96.0
    };
    let mut st = Box::new(AppState {
        hwnd,
        dark,
        scale: wdpi,
        w: (cr.right as f32 / wdpi).max(1.0),
        h: (cr.bottom as f32 / wdpi).max(1.0),
        cam_names: Vec::new(),
        cam_idx: 0,
        reader: None,
        frame: None,
        mirror: crate::reg::our_dword("CameraNoMirror") == 0,
        grid: crate::reg::our_dword("CameraGrid") != 0,
        mode: Mode::Photo,
        zoom: 1.0,
        zoom_open: false,
        delay_idx: (crate::reg::our_dword("CameraTimer") as usize).min(DELAYS.len() - 1),
        countdown: None,
        rec: None,
        last: None,
        flash: None,
        error: None,
        privacy_block: false,
        toast: None,
        no_hw,
        test_frame,
        hover: None,
        pressed: None,
        hits: Vec::new(),
        tracking: false,
        msg_settings: settings_msg(),
        resume_cam: false,
    });
    st.open_camera(0);
    STATE.with(|c| *c.borrow_mut() = Some(st));
    crate::app_frame::follow_title(hwnd, "Camera");
    aether_shell_core::guide::on(hwnd, "camera");
    if !restore_window(hwnd, "CameraWindow") {
        // SAFETY: our window.
        crate::app_frame::show_first(hwnd);
    }
    // SAFETY: our window.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    let mut msg = MSG::default();
    // SAFETY: standard message loop.
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    STATE.with(|c| *c.borrow_mut() = None);
    // SAFETY: matching shutdown of the start-up above.
    unsafe {
        let _ = MFShutdown();
        CoUninitialize();
    }
    0
}

/// #202020 caption and border so the title bar blends into the app background, as in the Windows Camera app.
fn black_caption(h: HWND) {
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR};
    // COLORREF 0x00BBGGRR: #202020, the Camera app background.
    let black: u32 = 0x0020_2020;
    let text: u32 = 0x00FF_FFFF;
    // SAFETY: DWM attributes with pointers to local values; ignored on builds without them.
    unsafe {
        let _ = DwmSetWindowAttribute(h, DWMWA_CAPTION_COLOR, &black as *const u32 as _, 4);
        let _ = DwmSetWindowAttribute(h, DWMWA_BORDER_COLOR, &black as *const u32 as _, 4);
        let _ = DwmSetWindowAttribute(h, DWMWA_TEXT_COLOR, &text as *const u32 as _, 4);
    }
}
