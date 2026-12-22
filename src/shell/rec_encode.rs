//! MP4 encoding and sound capture for the screen recorder (`screen_rec.rs`).
//!
//! `Encoder` writes H.264 video and, optionally, AAC sound with Media Foundation. `Mixer` captures the
//! system sound (WASAPI loopback) and/or the microphone, lines both up on the recording's clock, and mixes
//! them to 48 kHz stereo. Windows delivers no loopback data while nothing plays, so gaps become silence.
//! Everything here runs on the recorder's worker thread.

use std::collections::VecDeque;
use std::path::Path;
use windows::core::HSTRING;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

pub const RATE: i64 = 48_000;
const FPS: u64 = 30;
/// How far the written sound stays behind the clock, so late packets still land in place.
const LATENCY: i64 = RATE * 15 / 100;
/// A jump this large between packets is a real gap (30 ms); smaller ones are timer jitter.
const GAP: i64 = RATE * 30 / 1000;

pub struct Encoder {
    writer: IMFSinkWriter,
    video: u32,
    audio: Option<u32>,
    frame_len: usize,
    frames_written: i64,
}

impl Encoder {
    /// Create `path` for `w`x`h` BGRA frames (both even). Falls back to no sound if AAC is unavailable.
    pub fn open(path: &Path, w: i32, h: i32, with_audio: bool) -> Option<Encoder> {
        if with_audio {
            if let Some(e) = Self::build(path, w, h, true) {
                return Some(e);
            }
            let _ = std::fs::remove_file(path);
        }
        Self::build(path, w, h, false)
    }

    fn build(path: &Path, w: i32, h: i32, with_audio: bool) -> Option<Encoder> {
        let url = HSTRING::from(path.to_string_lossy().as_ref());
        let size = ((w as u64) << 32) | h as u64;
        let rate = (FPS << 32) | 1;
        let bitrate = ((w as u64 * h as u64 * FPS) / 10).clamp(2_000_000, 20_000_000) as u32;
        // SAFETY: Media Foundation objects used on this thread only; MFStartup was called by the caller.
        unsafe {
            let mut attrs: Option<IMFAttributes> = None;
            if MFCreateAttributes(&mut attrs, 1).is_ok() {
                if let Some(a) = attrs.as_ref() {
                    let _ = a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1);
                }
            }
            let writer = MFCreateSinkWriterFromURL(&url, None, attrs.as_ref()).ok()?;
            let video_type = |sub: &windows::core::GUID| -> Option<IMFMediaType> {
                let t = MFCreateMediaType().ok()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).ok()?;
                t.SetGUID(&MF_MT_SUBTYPE, sub).ok()?;
                t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).ok()?;
                t.SetUINT64(&MF_MT_FRAME_SIZE, size).ok()?;
                t.SetUINT64(&MF_MT_FRAME_RATE, rate).ok()?;
                t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1).ok()?;
                Some(t)
            };
            let out = video_type(&MFVideoFormat_H264)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate).ok()?;
            let video = writer.AddStream(&out).ok()?;
            let inp = video_type(&MFVideoFormat_RGB32)?;
            inp.SetUINT32(&MF_MT_DEFAULT_STRIDE, (w * 4) as u32).ok()?;
            writer.SetInputMediaType(video, &inp, None).ok()?;

            let audio = if with_audio {
                let audio_type = |sub: &windows::core::GUID, bytes_per_s: u32| -> Option<IMFMediaType> {
                    let t = MFCreateMediaType().ok()?;
                    t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).ok()?;
                    t.SetGUID(&MF_MT_SUBTYPE, sub).ok()?;
                    t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).ok()?;
                    t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE as u32).ok()?;
                    t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2).ok()?;
                    t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes_per_s).ok()?;
                    Some(t)
                };
                let s = writer.AddStream(&audio_type(&MFAudioFormat_AAC, 24_000)?).ok()?;
                let pcm = audio_type(&MFAudioFormat_PCM, RATE as u32 * 4)?;
                pcm.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4).ok()?;
                writer.SetInputMediaType(s, &pcm, None).ok()?;
                Some(s)
            } else {
                None
            };
            writer.BeginWriting().ok()?;
            Some(Encoder { writer, video, audio, frame_len: (w * h * 4) as usize, frames_written: 0 })
        }
    }

    pub fn has_audio(&self) -> bool {
        self.audio.is_some()
    }

    fn sample(&self, stream: u32, data: &[u8], time: i64, duration: i64) -> bool {
        // SAFETY: the buffer is allocated with `data.len()` bytes and locked for the copy.
        unsafe {
            let Ok(buf) = MFCreateMemoryBuffer(data.len() as u32) else { return false };
            let mut p: *mut u8 = std::ptr::null_mut();
            if buf.Lock(&mut p, None, None).is_err() || p.is_null() {
                return false;
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
            let _ = buf.Unlock();
            let _ = buf.SetCurrentLength(data.len() as u32);
            let Ok(s) = MFCreateSample() else { return false };
            let _ = s.AddBuffer(&buf);
            let _ = s.SetSampleTime(time);
            let _ = s.SetSampleDuration(duration);
            self.writer.WriteSample(stream, &s).is_ok()
        }
    }

    /// Write one frame at `time` (100 ns units since the start).
    pub fn video(&self, bgra: &[u8], time: i64) -> bool {
        bgra.len() >= self.frame_len && self.sample(self.video, &bgra[..self.frame_len], time, 10_000_000 / FPS as i64)
    }

    /// Append interleaved 48 kHz stereo sound right after the sound written so far.
    pub fn audio(&mut self, pcm: &[i16]) -> bool {
        let Some(stream) = self.audio else { return false };
        let n = pcm.len() as i64 / 2;
        if n == 0 {
            return true;
        }
        let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
        let to_time = |f: i64| f * 10_000_000 / RATE;
        let t = to_time(self.frames_written);
        let ok = self.sample(stream, &bytes, t, to_time(self.frames_written + n) - t);
        self.frames_written += n;
        ok
    }

    pub fn finish(self) -> bool {
        // SAFETY: completes the file; the writer is dropped afterwards.
        unsafe { self.writer.Finalize() }.is_ok()
    }
}

/// Current time of the clock WASAPI stamps its packets with, in 100 ns units.
pub fn clock_now() -> i64 {
    let (mut c, mut f) = (0i64, 0i64);
    // SAFETY: plain output parameters.
    unsafe {
        let _ = QueryPerformanceCounter(&mut c);
        let _ = QueryPerformanceFrequency(&mut f);
    }
    (c as i128 * 10_000_000 / f.max(1) as i128) as i64
}

/// Sound waiting to be written, with its head at a fixed position on the recording's clock.
#[derive(Default)]
pub struct Lane {
    queue: VecDeque<i16>,
    /// Position (in frames) of the first queued sample.
    head: i64,
}

impl Lane {
    /// Add `pcm` that was captured at frame `at`; `None` = right after the previous packet.
    pub fn push(&mut self, at: Option<i64>, pcm: &[i16]) {
        let end = self.head + self.queue.len() as i64 / 2;
        let mut skip = 0;
        if let Some(at) = at {
            if at - end > GAP {
                self.queue.extend(std::iter::repeat_n(0i16, ((at - end) * 2) as usize));
            } else if self.queue.is_empty() && end - at > GAP {
                // Captured before the part already written: drop what is too late.
                skip = (((end - at) * 2) as usize).min(pcm.len());
            }
        }
        self.queue.extend(&pcm[skip..]);
    }

    /// Take the frames up to position `until`, with silence where nothing was captured.
    fn take_into(&mut self, until: i64, out: &mut [i32]) {
        for slot in out.iter_mut() {
            *slot += self.queue.pop_front().unwrap_or(0) as i32;
        }
        self.head = until;
    }
}

/// Mix the lanes from their common head up to frame `until`.
pub fn mix(lanes: &mut [Lane], from: i64, until: i64) -> Vec<i16> {
    if until <= from {
        return Vec::new();
    }
    let mut sum = vec![0i32; ((until - from) * 2) as usize];
    for l in lanes {
        l.take_into(until, &mut sum);
    }
    sum.into_iter().map(|v| v.clamp(i16::MIN as i32, i16::MAX as i32) as i16).collect()
}

struct Source {
    client: IAudioClient,
    capture: IAudioCaptureClient,
}

impl Source {
    /// Default speakers (their output) or default microphone, converted to 48 kHz stereo by Windows.
    fn open(system_sound: bool) -> windows::core::Result<Source> {
        let fmt = WAVEFORMATEX {
            wFormatTag: 1, // PCM
            nChannels: 2,
            nSamplesPerSec: RATE as u32,
            nAvgBytesPerSec: RATE as u32 * 4,
            nBlockAlign: 4,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let mut flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        if system_sound {
            flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
        }
        // SAFETY: COM is initialized on this thread; `fmt` lives for the call.
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let dev = en.GetDefaultAudioEndpoint(if system_sound { eRender } else { eCapture }, eConsole)?;
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
            // One second of buffer: the worker reads about 30 times per second.
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 10_000_000, 0, &fmt, None)?;
            let capture: IAudioCaptureClient = client.GetService()?;
            Ok(Source { client, capture })
        }
    }

    /// Move everything captured so far into `lane`. `t0` = recording start on `clock_now`'s clock.
    fn drain(&self, lane: &mut Lane, t0: i64) {
        // SAFETY: each GetBuffer is matched by ReleaseBuffer; the data is copied in between.
        unsafe {
            while self.capture.GetNextPacketSize().unwrap_or(0) > 0 {
                let mut data: *mut u8 = std::ptr::null_mut();
                let (mut frames, mut flags, mut qpc) = (0u32, 0u32, 0u64);
                if self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut qpc)).is_err() {
                    return;
                }
                let n = frames as usize * 2;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null();
                let bad_time = flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0;
                let at = (!bad_time).then(|| (qpc as i64 - t0) * RATE / 10_000_000);
                if silent {
                    lane.push(at, &vec![0i16; n]);
                } else {
                    lane.push(at, std::slice::from_raw_parts(data as *const i16, n));
                }
                let _ = self.capture.ReleaseBuffer(frames);
            }
        }
    }
}

/// System sound and/or microphone on one track.
pub struct Mixer {
    sources: Vec<Source>,
    lanes: Vec<Lane>,
    written: i64,
    /// A requested source that couldn't be opened, for the message after recording.
    pub missing: Option<&'static str>,
}

impl Mixer {
    pub fn open(system_sound: bool, mic: bool) -> Mixer {
        let mut m = Mixer { sources: Vec::new(), lanes: Vec::new(), written: 0, missing: None };
        for (want, is_system, name) in [(system_sound, true, "system sound"), (mic, false, "the microphone")] {
            if !want {
                continue;
            }
            match Source::open(is_system) {
                Ok(s) => {
                    m.sources.push(s);
                    m.lanes.push(Lane::default());
                }
                Err(e) => {
                    crate::log::log(&format!("screen_rec: {name} unavailable: {e}"));
                    m.missing = Some(name);
                }
            }
        }
        m
    }

    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    pub fn start(&self) {
        for s in &self.sources {
            // SAFETY: initialized client.
            let _ = unsafe { s.client.Start() };
        }
    }

    /// Next stretch of mixed sound. `elapsed` = recording time in 100 ns units; `last` writes everything.
    pub fn next(&mut self, t0: i64, elapsed: i64, last: bool) -> Vec<i16> {
        for (s, l) in self.sources.iter().zip(&mut self.lanes) {
            s.drain(l, t0);
        }
        let until = elapsed * RATE / 10_000_000 - if last { 0 } else { LATENCY };
        let out = mix(&mut self.lanes, self.written, until);
        self.written = self.written.max(until);
        out
    }
}

impl Drop for Mixer {
    fn drop(&mut self) {
        for s in &self.sources {
            // SAFETY: stopping an idle client is harmless.
            let _ = unsafe { s.client.Stop() };
        }
    }
}
