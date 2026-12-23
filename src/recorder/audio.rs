//! Sound of the Sound Recorder: microphone to M4A (AAC) on a worker thread, playback, and the picture of a sound.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::core::{implement, Interface, BSTR, HSTRING, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, STGM_READ,
};

/// Speech and music in one channel: what a microphone delivers.
pub const RATE: u32 = 48_000;
/// AAC at 128 kbit/s, about 1 MB per minute.
const AAC_BYTES_PER_S: u32 = 16_000;
/// One bar of the picture per this many frames (20 ms).
pub const BAR: usize = RATE as usize / 50;
pub const BARS_PER_S: f64 = 50.0;

/// Why a recording could not start or ended by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    NoMicrophone,
    /// Windows privacy settings keep desktop apps away from the microphone.
    NotAllowed,
    /// Unplugged or switched off while recording. What was recorded before is kept.
    Lost,
    /// The file could not be written (no space, no rights).
    File,
    Other(i32),
}

fn trouble(e: &windows::core::Error) -> Trouble {
    match e.code().0 as u32 {
        0x8007_0490 | 0x8889_0004 => Trouble::NoMicrophone,
        0x8007_0005 => Trouble::NotAllowed,
        _ => Trouble::Other(e.code().0),
    }
}

/// COM and Media Foundation for the length of one job on a worker thread.
struct Media;

impl Media {
    fn start() -> Media {
        // SAFETY: paired in Drop on the same thread.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let _ = MFStartup(MF_VERSION, MFSTARTUP_FULL);
        }
        Media
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        // SAFETY: pairs with start().
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mic {
    pub id: String,
    pub name: String,
}

/// Connected microphones. COM must be ready on this thread.
pub fn microphones() -> Vec<Mic> {
    // SAFETY: enumeration with out-parameters; the id string is freed after copying.
    unsafe {
        let list = || -> windows::core::Result<Vec<Mic>> {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let all = en.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
            let mut out = Vec::new();
            for i in 0..all.GetCount()? {
                let d = all.Item(i)?;
                let raw = d.GetId()?;
                let id = raw.to_string().unwrap_or_default();
                CoTaskMemFree(Some(raw.0 as _));
                let name = d.OpenPropertyStore(STGM_READ).and_then(|p| p.GetValue(&PKEY_Device_FriendlyName)).map(|v| v.to_string()).unwrap_or_default();
                out.push(Mic { name: if name.is_empty() { "Microphone".into() } else { name }, id });
            }
            Ok(out)
        };
        list().unwrap_or_default()
    }
}

/// Where the sound comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// None = the microphone Windows uses.
    Mic(Option<String>),
    /// A made-up tone, for tests and pictures of the window: no device is opened.
    Tone,
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    paused: AtomicBool,
    started: AtomicBool,
    ended: AtomicBool,
    frames: AtomicU64,
    bars: Mutex<Vec<f32>>,
    trouble: Mutex<Option<Trouble>>,
}

/// A running recording. Everything slow happens on its own thread.
pub struct Recording {
    s: Arc<Shared>,
    pub path: PathBuf,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Recording {
    pub fn start(path: &Path, from: Source) -> Recording {
        let s = Arc::new(Shared::default());
        let (s2, p2) = (s.clone(), path.to_path_buf());
        let thread = std::thread::Builder::new()
            .name("sound-recorder".into())
            .spawn(move || {
                {
                    let _m = Media::start();
                    if let Err(t) = record(&p2, &from, &s2) {
                        *s2.trouble.lock().unwrap_or_else(|e| e.into_inner()) = Some(t);
                    }
                    if s2.frames.load(Ordering::SeqCst) == 0 {
                        let _ = std::fs::remove_file(&p2); // nothing was recorded: no empty file
                    }
                }
                s2.ended.store(true, Ordering::SeqCst);
            })
            .ok();
        if thread.is_none() {
            s.ended.store(true, Ordering::SeqCst);
        }
        Recording { s, path: path.to_path_buf(), thread }
    }

    /// The microphone delivers sound.
    pub fn running(&self) -> bool {
        self.s.started.load(Ordering::SeqCst)
    }

    /// The file is complete (or there is none, see `trouble` and `seconds`).
    pub fn ended(&self) -> bool {
        self.s.ended.load(Ordering::SeqCst)
    }

    pub fn trouble(&self) -> Option<Trouble> {
        *self.s.trouble.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn seconds(&self) -> f64 {
        self.s.frames.load(Ordering::SeqCst) as f64 / RATE as f64
    }

    pub fn paused(&self) -> bool {
        self.s.paused.load(Ordering::SeqCst)
    }

    pub fn pause(&self, on: bool) {
        self.s.paused.store(on, Ordering::SeqCst);
    }

    /// The last `n` bars, oldest first.
    pub fn tail(&self, n: usize) -> Vec<f32> {
        let b = self.s.bars.lock().unwrap_or_else(|e| e.into_inner());
        b[b.len().saturating_sub(n)..].to_vec()
    }

    /// Finish the file; `ended` tells when it is done.
    pub fn stop(&self) {
        self.s.stop.store(true, Ordering::SeqCst);
    }

    /// Finish and wait (Windows is shutting down).
    pub fn stop_now(&mut self) {
        self.stop();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.stop_now();
    }
}

struct Writer {
    w: IMFSinkWriter,
    stream: u32,
    frames: i64,
}

impl Writer {
    fn open(path: &Path) -> windows::core::Result<Writer> {
        let url = HSTRING::from(path.to_string_lossy().as_ref());
        let kind = |sub: &windows::core::GUID, per_s: u32| -> windows::core::Result<IMFMediaType> {
            // SAFETY: plain attribute setters on a new object.
            unsafe {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                t.SetGUID(&MF_MT_SUBTYPE, sub)?;
                t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
                t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 1)?;
                t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, per_s)?;
                Ok(t)
            }
        };
        // SAFETY: Media Foundation objects used on this thread only.
        unsafe {
            let mut a: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut a, 1)?;
            if let Some(a) = &a {
                a.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            }
            let w = MFCreateSinkWriterFromURL(&url, None, a.as_ref())?;
            let stream = w.AddStream(&kind(&MFAudioFormat_AAC, AAC_BYTES_PER_S)?)?;
            let pcm = kind(&MFAudioFormat_PCM, RATE * 2)?;
            pcm.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 2)?;
            w.SetInputMediaType(stream, &pcm, None)?;
            w.BeginWriting()?;
            Ok(Writer { w, stream, frames: 0 })
        }
    }

    fn write(&mut self, pcm: &[i16]) -> windows::core::Result<()> {
        if pcm.is_empty() {
            return Ok(());
        }
        let time = |f: i64| f * 10_000_000 / RATE as i64;
        let (t0, t1) = (time(self.frames), time(self.frames + pcm.len() as i64));
        // SAFETY: the buffer has room for all samples and is locked for the copy.
        unsafe {
            let bytes = (pcm.len() * 2) as u32;
            let b = MFCreateMemoryBuffer(bytes)?;
            let mut p: *mut u8 = std::ptr::null_mut();
            b.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(pcm.as_ptr() as *const u8, p, bytes as usize);
            b.Unlock()?;
            b.SetCurrentLength(bytes)?;
            let s = MFCreateSample()?;
            s.AddBuffer(&b)?;
            s.SetSampleTime(t0)?;
            s.SetSampleDuration(t1 - t0)?;
            self.w.WriteSample(self.stream, &s)?;
        }
        self.frames += pcm.len() as i64;
        Ok(())
    }

    fn finish(self) -> windows::core::Result<()> {
        // SAFETY: completes the file. Without any sample there is nothing to complete.
        if self.frames == 0 { Ok(()) } else { unsafe { self.w.Finalize() } }
    }
}

/// Loudest sample per bar, across the borders of the packets.
#[derive(Default)]
pub struct Meter {
    n: usize,
    max: i32,
}

impl Meter {
    /// `per` = samples per bar.
    pub fn feed(&mut self, pcm: &[i16], per: usize, out: &mut Vec<f32>) {
        for &s in pcm {
            self.max = self.max.max((s as i32).abs());
            self.n += 1;
            if self.n >= per.max(1) {
                out.push((self.max as f32 / 32768.0).min(1.0));
                (self.n, self.max) = (0, 0);
            }
        }
    }
}

struct Input {
    client: IAudioClient,
    capture: IAudioCaptureClient,
}

impl Input {
    fn open(id: Option<&str>) -> windows::core::Result<Input> {
        let fmt = WAVEFORMATEX { wFormatTag: 1, nChannels: 1, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * 2, nBlockAlign: 2, wBitsPerSample: 16, cbSize: 0 };
        // SAFETY: COM is ready on this thread; fmt and the id live for the calls.
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            // A microphone chosen earlier may be gone: use the one Windows uses then.
            let dev = id.and_then(|id| en.GetDevice(&HSTRING::from(id)).ok()).filter(|d| d.GetState().is_ok_and(|s| s == DEVICE_STATE_ACTIVE));
            let dev = match dev {
                Some(d) => d,
                None => en.GetDefaultAudioEndpoint(eCapture, eConsole)?,
            };
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
            let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 10_000_000, 0, &fmt, None)?;
            let capture: IAudioCaptureClient = client.GetService()?;
            Ok(Input { client, capture })
        }
    }

    /// Everything captured since the last call.
    fn read(&self, out: &mut Vec<i16>) -> windows::core::Result<()> {
        // SAFETY: each GetBuffer is matched by ReleaseBuffer; the data is copied in between.
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let mut data: *mut u8 = std::ptr::null_mut();
                let (mut n, mut flags) = (0u32, 0u32);
                self.capture.GetBuffer(&mut data, &mut n, &mut flags, None, None)?;
                if data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    out.resize(out.len() + n as usize, 0);
                } else {
                    out.extend_from_slice(std::slice::from_raw_parts(data as *const i16, n as usize));
                }
                self.capture.ReleaseBuffer(n)?;
            }
        }
        Ok(())
    }
}

fn record(path: &Path, from: &Source, s: &Shared) -> Result<(), Trouble> {
    let mut input = match from {
        Source::Mic(id) => Some(Input::open(id.as_deref()).map_err(|e| trouble(&e))?),
        Source::Tone => None,
    };
    let mut w = Writer::open(path).map_err(|_| Trouble::File)?;
    if let Some(i) = &input {
        // SAFETY: initialized client.
        unsafe { i.client.Start() }.map_err(|e| trouble(&e))?;
    }
    s.started.store(true, Ordering::SeqCst);
    let mut meter = Meter::default();
    let (mut pcm, mut was_paused, mut tone) = (Vec::<i16>::new(), false, 0u64);
    let mut end = Ok(());
    loop {
        let stop = s.stop.load(Ordering::SeqCst);
        let paused = s.paused.load(Ordering::SeqCst);
        pcm.clear();
        match &mut input {
            Some(i) => {
                if paused != was_paused {
                    // SAFETY: initialized client. Sound captured before the pause is still read below.
                    let r = unsafe { if paused { i.client.Stop() } else { i.client.Start() } };
                    if r.is_err() {
                        end = Err(Trouble::Lost);
                    }
                }
                if i.read(&mut pcm).is_err() {
                    end = Err(Trouble::Lost);
                }
            }
            None if !paused => {
                for _ in 0..BAR {
                    let t = tone as f32 / RATE as f32;
                    let swell = 0.15 + 0.75 * (t * 1.7).sin().abs() * (0.6 + 0.4 * (t * 9.0).sin());
                    pcm.push(((t * 440.0 * std::f32::consts::TAU).sin() * swell * 32000.0) as i16);
                    tone += 1;
                }
            }
            None => {}
        }
        was_paused = paused;
        if w.write(&pcm).is_err() {
            end = Err(Trouble::File);
        }
        meter.feed(&pcm, BAR, &mut s.bars.lock().unwrap_or_else(|e| e.into_inner()));
        s.frames.store(w.frames as u64, Ordering::SeqCst);
        if stop || end.is_err() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if let Some(i) = &input {
        // SAFETY: initialized client; stopping a lost device only fails.
        let _ = unsafe { i.client.Stop() };
    }
    if w.finish().is_err() {
        return Err(Trouble::File);
    }
    end
}

/// Length and picture of a sound file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wave {
    pub seconds: f64,
    /// Loudness 0..=1, `BARS_PER_S` per second.
    pub bars: Vec<f32>,
}

unsafe fn reader_seconds(r: &IMFSourceReader) -> f64 {
    r.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
        .ok()
        .and_then(|v| u64::try_from(&v).ok())
        .map_or(0.0, |t| t as f64 / 10_000_000.0)
}

/// Length of each file, on the calling worker thread. `tell` returns false to stop.
pub fn lengths(files: &[PathBuf], tell: impl Fn(&Path, f64) -> bool) {
    let _m = Media::start();
    for f in files {
        // SAFETY: the reader is used on this thread only.
        let s = unsafe { MFCreateSourceReaderFromURL(&HSTRING::from(f.to_string_lossy().as_ref()), None).map(|r| reader_seconds(&r)) };
        if !tell(f, s.unwrap_or(0.0)) {
            return;
        }
    }
}

/// Read a whole file for its picture. None when it can't be read or `go_on` says stop.
pub fn wave(path: &Path, go_on: impl Fn() -> bool) -> Option<Wave> {
    let _m = Media::start();
    // SAFETY: the reader is used on this thread only; locked buffers are unlocked again.
    unsafe {
        let r = MFCreateSourceReaderFromURL(&HSTRING::from(path.to_string_lossy().as_ref()), None).ok()?;
        let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let _ = r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false);
        r.SetStreamSelection(stream, true).ok()?;
        let want = MFCreateMediaType().ok()?;
        want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).ok()?;
        want.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).ok()?;
        want.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).ok()?;
        r.SetCurrentMediaType(stream, None, &want).ok()?;
        let got = r.GetCurrentMediaType(stream).ok()?;
        let rate = got.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).ok()? as usize;
        let ch = got.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).ok()?.max(1) as usize;
        let per = (rate as f64 / BARS_PER_S) as usize * ch;
        let mut out = Wave { seconds: reader_seconds(&r), bars: Vec::new() };
        let (mut meter, mut samples) = (Meter::default(), 0usize);
        loop {
            if !go_on() {
                return None;
            }
            let (mut flags, mut s) = (0u32, None);
            r.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut s)).ok()?;
            if let Some(b) = s.and_then(|s: IMFSample| s.ConvertToContiguousBuffer().ok()) {
                let (mut p, mut n) = (std::ptr::null_mut::<u8>(), 0u32);
                if b.Lock(&mut p, None, Some(&mut n)).is_ok() {
                    let pcm = std::slice::from_raw_parts(p as *const i16, n as usize / 2);
                    meter.feed(pcm, per, &mut out.bars);
                    samples += pcm.len();
                    let _ = b.Unlock();
                }
            }
            if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 | MF_SOURCE_READERF_ERROR.0) as u32 != 0 {
                break;
            }
        }
        if out.seconds <= 0.0 {
            out.seconds = samples as f64 / (rate.max(1) * ch) as f64;
        }
        Some(out)
    }
}

/// The player asks for its state when it needs it, so events are not used.
#[implement(IMFMediaEngineNotify)]
struct Quiet;

impl IMFMediaEngineNotify_Impl for Quiet_Impl {
    fn EventNotify(&self, _e: u32, _p1: usize, _p2: u32) -> windows::core::Result<()> {
        Ok(())
    }
}

/// Plays one file at a time, on the thread that made it.
pub struct Player {
    e: IMFMediaEngine,
}

impl Player {
    pub fn new() -> windows::core::Result<Player> {
        // SAFETY: created and used on the UI thread, which has COM ready.
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
            let mut a = None;
            MFCreateAttributes(&mut a, 1)?;
            let a = a.ok_or_else(windows::core::Error::empty)?;
            let n: IMFMediaEngineNotify = Quiet.into();
            a.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &n)?;
            let f: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            Ok(Player { e: f.CreateInstance(MF_MEDIA_ENGINE_AUDIOONLY.0 as u32, &a)? })
        }
    }

    pub fn open(&self, p: &Path) -> bool {
        // SAFETY: the engine copies the path.
        unsafe {
            let _ = self.e.SetAutoPlay(false);
            self.e.SetSource(&BSTR::from(p.to_string_lossy().as_ref())).is_ok()
        }
    }

    /// Let go of the file, so that it can be renamed or deleted.
    pub fn close(&self) {
        // SAFETY: an empty source unloads the file.
        unsafe {
            let _ = self.e.Pause();
            let _ = self.e.SetSource(&BSTR::new());
        }
    }

    pub fn play(&self) {
        // SAFETY: plain call.
        let _ = unsafe { self.e.Play() };
    }

    pub fn pause(&self) {
        // SAFETY: plain call.
        let _ = unsafe { self.e.Pause() };
    }

    pub fn playing(&self) -> bool {
        // SAFETY: plain getters.
        unsafe { !self.e.IsPaused().as_bool() && !self.e.IsEnded().as_bool() }
    }

    pub fn ended(&self) -> bool {
        // SAFETY: plain getter.
        unsafe { self.e.IsEnded().as_bool() }
    }

    pub fn time(&self) -> f64 {
        // SAFETY: plain getter.
        unsafe { self.e.GetCurrentTime() }
    }

    pub fn seek(&self, t: f64) {
        // SAFETY: plain setter.
        let _ = unsafe { self.e.SetCurrentTime(t.max(0.0)) };
    }

    pub fn speed(&self, r: f64) {
        // SAFETY: plain setters; the default rate is used after the next file is opened.
        unsafe {
            let _ = self.e.SetDefaultPlaybackRate(r);
            let _ = self.e.SetPlaybackRate(r);
        }
    }

    pub fn mute(&self, on: bool) {
        // SAFETY: plain setter.
        let _ = unsafe { self.e.SetMuted(on) };
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // SAFETY: pairs with new().
        unsafe {
            let _ = self.e.Shutdown();
            let _ = MFShutdown();
        }
    }
}
