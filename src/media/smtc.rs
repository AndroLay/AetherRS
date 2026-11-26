//! System media transport controls: what is playing, play state, timeline, and album art for media keys, the
//! Windows media flyout, the lock screen, and the AetherRS notch. Button presses arrive on a WinRT thread and are
//! posted to the player window as `WM_SMTC` (`WPARAM` = button) or `WM_SMTC_SEEK` (`WPARAM` = milliseconds).

use windows::core::{factory, HSTRING};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs, SystemMediaTransportControls,
    SystemMediaTransportControlsButtonPressedEventArgs, SystemMediaTransportControlsTimelineProperties,
};
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use super::meta::{Art, Tags};

pub const WM_SMTC: u32 = WM_APP + 4;
pub const WM_SMTC_SEEK: u32 = WM_APP + 5;

pub const B_PLAY: usize = 0;
pub const B_PAUSE: usize = 1;
pub const B_STOP: usize = 2;
pub const B_NEXT: usize = 6;
pub const B_PREV: usize = 7;

pub struct Smtc {
    c: SystemMediaTransportControls,
    tokens: (i64, i64),
}

fn span(t: f64) -> TimeSpan {
    TimeSpan { Duration: (t.max(0.0) * 10_000_000.0) as i64 }
}

impl Smtc {
    pub fn new(hwnd: HWND) -> Option<Smtc> {
        let interop = factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>().ok()?;
        // SAFETY: the window belongs to this process and outlives the controls (dropped before WM_DESTROY ends).
        let c: SystemMediaTransportControls = unsafe { interop.GetForWindow(hwnd) }.ok()?;
        let _ = c.SetIsEnabled(true);
        let _ = c.SetIsPlayEnabled(true);
        let _ = c.SetIsPauseEnabled(true);
        let _ = c.SetIsStopEnabled(true);
        let _ = c.SetIsNextEnabled(false);
        let _ = c.SetIsPreviousEnabled(false);
        let _ = c.SetPlaybackStatus(MediaPlaybackStatus::Closed);
        let h = hwnd.0 as isize;
        let pressed = c
            .ButtonPressed(&TypedEventHandler::<SystemMediaTransportControls, SystemMediaTransportControlsButtonPressedEventArgs>::new(
                move |_, args| {
                    if let Some(a) = args.as_ref() {
                        let b = a.Button()?.0 as usize;
                        // SAFETY: posting to the player window; a closed window drops it.
                        unsafe {
                            let _ = PostMessageW(Some(HWND(h as *mut _)), WM_SMTC, WPARAM(b), LPARAM(0));
                        }
                    }
                    Ok(())
                },
            ))
            .unwrap_or(0);
        let seek = c
            .PlaybackPositionChangeRequested(&TypedEventHandler::<SystemMediaTransportControls, PlaybackPositionChangeRequestedEventArgs>::new(
                move |_, args| {
                    if let Some(a) = args.as_ref() {
                        let ms = (a.RequestedPlaybackPosition()?.Duration / 10_000).max(0) as usize;
                        // SAFETY: as above.
                        unsafe {
                            let _ = PostMessageW(Some(HWND(h as *mut _)), WM_SMTC_SEEK, WPARAM(ms), LPARAM(0));
                        }
                    }
                    Ok(())
                },
            ))
            .unwrap_or(0);
        Some(Smtc { c, tokens: (pressed, seek) })
    }

    pub fn display(&self, t: &Tags, video: bool) {
        let Ok(d) = self.c.DisplayUpdater() else { return };
        let _ = d.ClearAll();
        if video {
            let _ = d.SetType(MediaPlaybackType::Video);
            if let Ok(v) = d.VideoProperties() {
                let _ = v.SetTitle(&HSTRING::from(&t.title));
                let _ = v.SetSubtitle(&HSTRING::from(&t.artist));
            }
        } else {
            let _ = d.SetType(MediaPlaybackType::Music);
            if let Ok(m) = d.MusicProperties() {
                let _ = m.SetTitle(&HSTRING::from(&t.title));
                let _ = m.SetArtist(&HSTRING::from(&t.artist));
                let _ = m.SetAlbumTitle(&HSTRING::from(&t.album));
            }
        }
        let _ = d.Update();
    }

    /// Album art as a BMP in memory (no temporary files).
    pub fn thumbnail(&self, art: Option<&Art>) {
        let Ok(d) = self.c.DisplayUpdater() else { return };
        let set = || -> windows::core::Result<()> {
            let a = art.ok_or_else(windows::core::Error::empty)?;
            let bytes = bmp(a);
            let stream = InMemoryRandomAccessStream::new()?;
            let w = DataWriter::CreateDataWriter(&stream)?;
            w.WriteBytes(&bytes)?;
            w.StoreAsync()?.get()?;
            let _ = w.DetachStream();
            stream.Seek(0)?;
            d.SetThumbnail(&RandomAccessStreamReference::CreateFromStream(&stream)?)?;
            Ok(())
        };
        if set().is_err() {
            let _ = d.SetThumbnail(None);
        }
        let _ = d.Update();
    }

    pub fn status(&self, playing: bool, failed: bool) {
        let s = if failed {
            MediaPlaybackStatus::Stopped
        } else if playing {
            MediaPlaybackStatus::Playing
        } else {
            MediaPlaybackStatus::Paused
        };
        let _ = self.c.SetPlaybackStatus(s);
    }

    pub fn can_skip(&self, prev: bool, next: bool) {
        let _ = self.c.SetIsPreviousEnabled(prev);
        let _ = self.c.SetIsNextEnabled(next);
    }

    pub fn timeline(&self, pos: f64, dur: f64) {
        let Ok(tl) = SystemMediaTransportControlsTimelineProperties::new() else { return };
        let _ = tl.SetStartTime(span(0.0));
        let _ = tl.SetEndTime(span(dur));
        let _ = tl.SetMinSeekTime(span(0.0));
        let _ = tl.SetMaxSeekTime(span(dur));
        let _ = tl.SetPosition(span(pos.min(dur.max(0.0))));
        let _ = self.c.UpdateTimelineProperties(&tl);
    }

    pub fn clear(&self) {
        let _ = self.c.SetPlaybackStatus(MediaPlaybackStatus::Closed);
        if let Ok(d) = self.c.DisplayUpdater() {
            let _ = d.ClearAll();
            let _ = d.Update();
        }
    }
}

impl Drop for Smtc {
    fn drop(&mut self) {
        let _ = self.c.RemoveButtonPressed(self.tokens.0);
        let _ = self.c.RemovePlaybackPositionChangeRequested(self.tokens.1);
        let _ = self.c.SetIsEnabled(false);
    }
}

/// 32-bit top-down BMP file from premultiplied BGRA (album art is opaque, so premultiplied == straight).
fn bmp(a: &Art) -> Vec<u8> {
    let data = a.px.len() as u32;
    let mut v = Vec::with_capacity(54 + a.px.len());
    v.extend_from_slice(b"BM");
    v.extend_from_slice(&(54 + data).to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&54u32.to_le_bytes());
    v.extend_from_slice(&40u32.to_le_bytes());
    v.extend_from_slice(&(a.w as i32).to_le_bytes());
    v.extend_from_slice(&(-(a.h as i32)).to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&32u16.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&data.to_le_bytes());
    v.extend_from_slice(&2835u32.to_le_bytes());
    v.extend_from_slice(&2835u32.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&a.px);
    v
}
