//! Media Foundation playback: one `IMFMediaEngine` in frame-server mode on the window's D3D11 device.
//! Engine events arrive on a Media Foundation thread and are posted to the window as `WM_MF_EVENT`
//! (`WPARAM` = event, `LPARAM` = param1, or the HRESULT for errors).

use windows::core::{implement, Interface, BSTR, HRESULT};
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
}

impl Engine {
    pub fn new(hwnd: HWND, dev: &ID3D11Device) -> windows::core::Result<Engine> {
        // SAFETY: Media Foundation objects created and used on the UI thread; the callback only posts messages.
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
            let mut token = 0u32;
            let mut mgr = None;
            MFCreateDXGIDeviceManager(&mut token, &mut mgr)?;
            let mgr = mgr.ok_or_else(windows::core::Error::empty)?;
            mgr.ResetDevice(dev, token)?;
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 3)?;
            let attrs = attrs.ok_or_else(windows::core::Error::empty)?;
            let notify: IMFMediaEngineNotify = Notify { hwnd: hwnd.0 as isize }.into();
            attrs.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
            attrs.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &mgr)?;
            attrs.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
            let f: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let me = f.CreateInstance(0, &attrs)?;
            Ok(Engine { me, _mgr: mgr })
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
        // SAFETY: final call before the engine is dropped.
        unsafe {
            let _ = self.me.Shutdown();
            let _ = MFShutdown();
        }
    }
}
