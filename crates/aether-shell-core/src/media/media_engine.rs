//! Media Foundation playback: one `IMFMediaEngine` in frame-server mode on the window's D3D11 device.
//! Engine events arrive on a Media Foundation thread and are posted to the window as `WM_MF_EVENT`
//! (`WPARAM` = event, `LPARAM` = param1, or the HRESULT for errors).

use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::{implement, Interface, BSTR, GUID, HRESULT};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, S_OK, WPARAM};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_MF_EVENT: u32 = WM_APP + 2;

pub const EV_LOADED: u32 = MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA.0 as u32;
pub const EV_CANPLAY: u32 = MF_MEDIA_ENGINE_EVENT_CANPLAY.0 as u32;
pub const EV_PLAYING: u32 = MF_MEDIA_ENGINE_EVENT_PLAYING.0 as u32;
pub const EV_PAUSE: u32 = MF_MEDIA_ENGINE_EVENT_PAUSE.0 as u32;
pub const EV_ENDED: u32 = MF_MEDIA_ENGINE_EVENT_ENDED.0 as u32;
pub const EV_TIME: u32 = MF_MEDIA_ENGINE_EVENT_TIMEUPDATE.0 as u32;
pub const EV_ERROR: u32 = MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32;
pub const EV_DURATION: u32 = MF_MEDIA_ENGINE_EVENT_DURATIONCHANGE.0 as u32;
pub const EV_FORMAT: u32 = MF_MEDIA_ENGINE_EVENT_FORMATCHANGE.0 as u32;
pub const EV_SEEKED: u32 = MF_MEDIA_ENGINE_EVENT_SEEKED.0 as u32;
/// The graphics card was reset.
pub const EV_LOST: u32 = MF_MEDIA_ENGINE_EVENT_RESOURCELOST.0 as u32;
/// A part of the file can't be shown (or heard) any more; the rest goes on.
pub const EV_STREAM: u32 = MF_MEDIA_ENGINE_EVENT_STREAMRENDERINGERROR.0 as u32;

#[implement(IMFMediaEngineNotify)]
struct Notify {
    hwnd: isize,
}

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, param1: usize, param2: u32) -> windows::core::Result<()> {
        let lp = if event == EV_ERROR { param2 as i32 as isize } else { param1 as isize };
        // SAFETY: posting to the player window; a closed window just drops the event.
        unsafe {
            let _ = PostMessageW(Some(HWND(self.hwnd as *mut _)), WM_MF_EVENT, WPARAM(event as usize), LPARAM(lp));
        }
        Ok(())
    }
}

pub struct Engine {
    pub me: IMFMediaEngine,
    _mgr: IMFDXGIDeviceManager,
    shut_down: AtomicBool,
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Ensures `MFStartup` is balanced by `MFShutdown` if engine creation fails mid-way.
struct MfInitGuard(bool);
impl Drop for MfInitGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances the `MFStartup` that armed this guard.
            let _ = unsafe { MFShutdown() };
        }
    }
}

impl Engine {
    pub fn new(hwnd: HWND, dev: &ID3D11Device) -> windows::core::Result<Engine> {
        Self::with(hwnd, dev, 0, false)
    }

    /// Without sound: the sound device isn't even opened (live wallpaper).
    pub fn silent(hwnd: HWND, dev: &ID3D11Device) -> windows::core::Result<Engine> {
        Self::with(hwnd, dev, MF_MEDIA_ENGINE_FORCEMUTE.0 as u32, false)
    }

    /// Live wallpaper variant: optionally opens with `MF_LOW_LATENCY` to keep the Media Foundation
    /// decode surface queue bounded and avoid huge startup RAM spikes on 4K/high-res videos.
    pub fn for_wallpaper(hwnd: HWND, dev: &ID3D11Device, silent: bool, low_latency: bool) -> windows::core::Result<Engine> {
        let flags = if silent { MF_MEDIA_ENGINE_FORCEMUTE.0 as u32 } else { 0 };
        Self::with(hwnd, dev, flags, low_latency)
    }

    fn with(hwnd: HWND, dev: &ID3D11Device, flags: u32, low_latency: bool) -> windows::core::Result<Engine> {
        // SAFETY: Media Foundation objects created and used on the UI thread; the callback only posts messages.
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
            let mut mf_guard = MfInitGuard(true);
            let mut token = 0u32;
            let mut mgr = None;
            MFCreateDXGIDeviceManager(&mut token, &mut mgr)?;
            let mgr = mgr.ok_or_else(windows::core::Error::empty)?;
            mgr.ResetDevice(dev, token)?;
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, if low_latency { 4 } else { 3 })?;
            let attrs = attrs.ok_or_else(windows::core::Error::empty)?;
            let notify: IMFMediaEngineNotify = Notify { hwnd: hwnd.0 as isize }.into();
            attrs.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
            attrs.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &mgr)?;
            attrs.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
            if low_latency {
                let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
            }
            let f: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let me = f.CreateInstance(flags, &attrs)?;
            mf_guard.0 = false;
            Ok(Engine { me, _mgr: mgr, shut_down: AtomicBool::new(false) })
        }
    }

    pub fn open(&self, path: &str, autoplay: bool) -> windows::core::Result<()> {
        // SAFETY: the engine copies the URL.
        unsafe {
            let _ = self.me.SetAutoPlay(autoplay);
            self.me.SetSource(&BSTR::from(path))
        }
    }

    /// Release the current file (the engine stays usable).
    pub fn close(&self) {
        // SAFETY: an empty source unloads the media.
        unsafe {
            let _ = self.me.SetSource(&BSTR::new());
        }
    }

    /// Repeat one: the engine restarts the item by itself.
    pub fn set_loop(&self, on: bool) {
        // SAFETY: plain setter.
        let _ = unsafe { self.me.SetLoop(on) };
    }

    /// Presentation time of a new video frame, or None when the frame did not change.
    pub fn new_frame(&self) -> Option<i64> {
        let mut pts = 0i64;
        // SAFETY: raw vtable call so S_FALSE ("no new frame") can be told apart from S_OK.
        let hr: HRESULT = unsafe { (Interface::vtable(&self.me).OnVideoStreamTick)(Interface::as_raw(&self.me), &mut pts) };
        (hr == S_OK).then_some(pts)
    }

    /// Copy the current video frame into `tex`, letterboxed inside `dst` (black borders).
    pub fn transfer(&self, tex: &ID3D11Texture2D, dst: RECT) -> bool {
        let black = MFARGB { rgbBlue: 0, rgbGreen: 0, rgbRed: 0, rgbAlpha: 255 };
        // SAFETY: the texture belongs to the same D3D11 device the engine renders with.
        unsafe { self.me.TransferVideoFrame(tex, None, &dst, Some(&black)) }.is_ok()
    }

    /// The part `(left, top, right, bottom)` of the current frame, each from 0 to 1, stretched over `dst`.
    pub fn transfer_part(&self, tex: &ID3D11Texture2D, part: (f32, f32, f32, f32), dst: RECT) -> bool {
        let from = MFVideoNormalizedRect { left: part.0, top: part.1, right: part.2, bottom: part.3 };
        // SAFETY: the texture belongs to the same D3D11 device the engine renders with.
        unsafe { self.me.TransferVideoFrame(tex, Some(&from), &dst, None) }.is_ok()
    }

    pub fn video_size(&self) -> Option<(u32, u32)> {
        let (mut w, mut h) = (0u32, 0u32);
        // SAFETY: out-parameters are locals.
        unsafe { self.me.GetNativeVideoSize(Some(&mut w), Some(&mut h)) }.ok()?;
        (w > 0 && h > 0).then_some((w, h))
    }

    pub fn has_video(&self) -> bool {
        // SAFETY: plain getter.
        unsafe { self.me.HasVideo().as_bool() }
    }

    pub fn paused(&self) -> bool {
        // SAFETY: plain getter.
        unsafe { self.me.IsPaused().as_bool() }
    }

    pub fn ended(&self) -> bool {
        // SAFETY: plain getter.
        unsafe { self.me.IsEnded().as_bool() }
    }

    pub fn time(&self) -> f64 {
        // SAFETY: plain getter.
        let t = unsafe { self.me.GetCurrentTime() };
        if t.is_finite() { t.max(0.0) } else { 0.0 }
    }

    pub fn duration(&self) -> f64 {
        // SAFETY: plain getter.
        let d = unsafe { self.me.GetDuration() };
        if d.is_finite() && d > 0.0 { d } else { 0.0 }
    }

    pub fn seek(&self, t: f64) {
        // SAFETY: plain setter.
        let _ = unsafe { self.me.SetCurrentTime(t.max(0.0)) };
    }

    pub fn play(&self) {
        // SAFETY: plain call.
        let _ = unsafe { self.me.Play() };
    }

    pub fn pause(&self) {
        // SAFETY: plain call.
        let _ = unsafe { self.me.Pause() };
    }

    pub fn set_volume(&self, v: f64, muted: bool) {
        // SAFETY: plain setters.
        unsafe {
            let _ = self.me.SetVolume(v.clamp(0.0, 1.0));
            let _ = self.me.SetMuted(muted);
        }
    }

    pub fn set_rate(&self, r: f64) {
        // SAFETY: plain setters.
        unsafe {
            let _ = self.me.SetDefaultPlaybackRate(r);
            let _ = self.me.SetPlaybackRate(r);
        }
    }

    /// Audio tracks of the open file: (stream, name, playing now). Files with one track give one entry.
    pub fn audio_tracks(&self) -> Vec<(u32, String, bool)> {
        use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
        let Ok(ex) = self.me.cast::<IMFMediaEngineEx>() else { return Vec::new() };
        let mut out = Vec::new();
        // SAFETY: getters with local out-parameters; the variants are cleared and the strings freed here.
        unsafe {
            let text = |i: u32, key: &GUID| -> Option<String> {
                let mut v = ex.GetStreamAttribute(i, key).ok()?;
                let s = PropVariantToStringAlloc(&v).ok().map(|p| {
                    let s = p.to_string().unwrap_or_default();
                    windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
                    s
                });
                let _ = PropVariantClear(&mut v);
                s.filter(|s| !s.trim().is_empty())
            };
            let guid_audio = "73647561"; // MFMediaType_Audio starts with the letters "auds"
            for i in 0..ex.GetNumberOfStreams().unwrap_or(0).min(64) {
                let major = text(i, &MF_MT_MAJOR_TYPE).unwrap_or_default();
                if !major.to_ascii_lowercase().contains(guid_audio) {
                    continue;
                }
                let on = ex.GetStreamSelection(i).is_ok_and(|b| b.as_bool());
                let name = text(i, &MF_SD_STREAM_NAME);
                let lang = text(i, &MF_SD_LANGUAGE).map(|l| language_name(&l));
                let label = match (name, lang) {
                    (Some(n), Some(l)) if !n.eq_ignore_ascii_case(&l) => format!("{n} ({l})"),
                    (Some(n), _) => n,
                    (None, Some(l)) => l,
                    _ => format!("Track {}", out.len() + 1),
                };
                out.push((i, label, on));
            }
        }
        out
    }

    /// One picture on or back; the video stays paused.
    pub fn step(&self, on: bool) -> bool {
        // SAFETY: a plain call on our own engine.
        self.me.cast::<IMFMediaEngineEx>().is_ok_and(|ex| unsafe { ex.FrameStep(on) }.is_ok())
    }

    /// Play audio stream `pick` and no other. The position stays where it is.
    pub fn select_audio(&self, pick: u32) -> bool {
        let Ok(ex) = self.me.cast::<IMFMediaEngineEx>() else { return false };
        // SAFETY: plain setters; nothing changes until ApplyStreamSelections.
        unsafe {
            for (i, _, _) in self.audio_tracks() {
                if ex.SetStreamSelection(i, i == pick).is_err() {
                    return false;
                }
            }
            ex.ApplyStreamSelections().is_ok()
        }
    }

    /// Readable text for the last error.
    pub fn error_text(&self, hr: i32) -> String {
        // SAFETY: plain getters.
        let code = unsafe { self.me.GetError() }.map(|e| unsafe { e.GetErrorCode() }).unwrap_or(0);
        let hr = hr as u32;
        match (code, hr) {
            (_, 0xC00D_36C4) | (_, 0xC00D_5212) | (4, _) => {
                "This file type or codec isn't supported. A video or audio extension from the Microsoft Store may be needed.".into()
            }
            (_, 0x8007_0002) | (_, 0x8007_0003) => "The file can't be found. It may have been moved or deleted.".into(),
            (_, 0x8007_0005) => "Access to this file was denied.".into(),
            (3, _) => "The file is damaged or can't be decoded.".into(),
            (2, _) => "A network error stopped playback.".into(),
            _ => format!("This file can't be played (0x{hr:08X})."),
        }
    }

    pub fn shutdown(&self) {
        if self.shut_down.swap(true, Ordering::AcqRel) {
            return;
        }
        // SAFETY: breaks IMFMediaEngine circular COM references (session, DXGI manager, callback)
        // and balances `MFStartup` exactly once, whether called explicitly or from `Drop`.
        unsafe {
            let _ = self.me.SetSource(&BSTR::new());
            let _ = self.me.Shutdown();
            let _ = MFShutdown();
        }
    }
}

/// "en" or "jpn" as a word; the code itself when Windows doesn't know it.
fn language_name(code: &str) -> String {
    use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SENGLISHLANGUAGENAME};
    let code = code.trim();
    if code.is_empty() || code.eq_ignore_ascii_case("und") {
        return "Unknown language".into();
    }
    let mut b = [0u16; 80];
    let w = crate::wide::to_wide_z(code);
    // SAFETY: NUL-terminated name, local buffer.
    let n = unsafe { GetLocaleInfoEx(crate::wide::pcw(&w), LOCALE_SENGLISHLANGUAGENAME, Some(&mut b)) };
    let s = crate::wide::from_wide(&b);
    if n > 1 && !s.is_empty() && !s.starts_with("Unknown") { s } else { code.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
    use windows::Win32::Graphics::Direct3D11::{D3D11CreateDevice, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION};
    use windows::Win32::UI::WindowsAndMessaging::*;

    #[test]
    fn language_codes_become_words() {
        assert_eq!(language_name("en"), "English");
        assert_eq!(language_name("id"), "Indonesian");
        assert_eq!(language_name("und"), "Unknown language");
        assert_eq!(language_name("x-odd-code"), "x-odd-code");
    }

    /// Needs a video with two audio tracks in AETHER_TWO_TRACKS. Plays muted, in a window that is never shown.
    #[test]
    #[ignore]
    fn switches_between_audio_tracks() {
        let file = std::env::var("AETHER_TWO_TRACKS").expect("AETHER_TWO_TRACKS");
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
            let h = CreateWindowExW(WINDOW_EX_STYLE(0), windows::core::w!("STATIC"), windows::core::w!(""), WS_POPUP, 0, 0, 64, 64, None, None, None, None).unwrap();
            let mut dev = None;
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, Default::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, None).unwrap();
            let e = Engine::new(h, dev.as_ref().unwrap()).unwrap();
            e.set_volume(0.0, true);
            e.open(&file, true).unwrap();
            let pump = |ms: u64| {
                let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
                let mut m = MSG::default();
                while std::time::Instant::now() < end {
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&m);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            };
            pump(1500);
            let t = e.audio_tracks();
            println!("{t:?} at {:.1}", e.time());
            assert_eq!(t.len(), 2);
            assert_eq!(t.iter().filter(|x| x.2).count(), 1, "one plays at a time");
            let other = t.iter().find(|x| !x.2).unwrap().0;
            let before = e.time();
            assert!(e.select_audio(other));
            pump(1200);
            let t = e.audio_tracks();
            println!("{t:?} at {:.1}", e.time());
            assert!(t.iter().find(|x| x.0 == other).unwrap().2);
            assert_eq!(t.iter().filter(|x| x.2).count(), 1);
            assert!(e.time() > before, "keeps playing");
            e.shutdown();
        }
    }

    /// Plays the video in AETHER_VIDEO for AETHER_SECONDS, muted and in a window that is never shown, the way the
    /// Media Player does. Prints what the engine says and every gap between two frames that can be seen.
    #[test]
    #[ignore]
    fn plays_without_stopping() {
        use std::time::{Duration, Instant};
        let file = std::env::var("AETHER_VIDEO").expect("AETHER_VIDEO");
        let secs: u64 = std::env::var("AETHER_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(30);
        // SAFETY: a hidden window, a device and an engine of this test, all used on this thread only.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
            let h = CreateWindowExW(WINDOW_EX_STYLE(0), windows::core::w!("STATIC"), windows::core::w!(""), WS_POPUP, 0, 0, 64, 64, None, None, None, None).unwrap();
            let mut dev = None;
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, Default::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, None).unwrap();
            let dev = dev.unwrap();
            let _ = dev.cast::<windows::Win32::Graphics::Direct3D11::ID3D11Multithread>().unwrap().SetMultithreadProtected(true);
            let e = Engine::new(h, &dev).unwrap();
            e.set_volume(0.0, true);
            e.open(&file, true).unwrap();
            let desc = windows::Win32::Graphics::Direct3D11::D3D11_TEXTURE2D_DESC {
                Width: 1920,
                Height: 1080,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BindFlags: (windows::Win32::Graphics::Direct3D11::D3D11_BIND_RENDER_TARGET.0 | windows::Win32::Graphics::Direct3D11::D3D11_BIND_SHADER_RESOURCE.0) as u32,
                ..Default::default()
            };
            let mut tex = None;
            dev.CreateTexture2D(&desc, None, Some(&mut tex)).unwrap();
            let tex = tex.unwrap();
            let (start, mut last, mut frames, mut gaps, mut slow) = (Instant::now(), Instant::now(), 0u32, 0u32, Duration::ZERO);
            let mut m = MSG::default();
            while start.elapsed() < Duration::from_secs(secs) {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    if m.message == WM_MF_EVENT && m.wParam.0 as u32 != EV_TIME {
                        println!("{:7.2} s  at {:6.2}  event {} ({:#x})", start.elapsed().as_secs_f32(), e.time(), m.wParam.0, m.lParam.0);
                    }
                    DispatchMessageW(&m);
                }
                if e.new_frame().is_some() {
                    let gap = last.elapsed();
                    if gap > Duration::from_millis(60) {
                        gaps += 1;
                        println!("{:7.2} s  at {:6.2}  no frame for {} ms", start.elapsed().as_secs_f32(), e.time(), gap.as_millis());
                    }
                    last = Instant::now();
                    let t = Instant::now();
                    e.transfer(&tex, RECT { left: 0, top: 0, right: 1920, bottom: 1080 });
                    slow = slow.max(t.elapsed());
                    frames += 1;
                } else {
                    let _ = windows::Win32::Graphics::Dwm::DwmFlush();
                }
            }
            println!("{frames} frames in {secs} s, {gaps} gaps, slowest transfer {} ms, now at {:.2}, paused {}", slow.as_millis(), e.time(), e.paused());
            e.shutdown();
        }
    }
}
