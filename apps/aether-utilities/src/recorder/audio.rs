//! Sound of the Sound Recorder: microphone to M4A (AAC) on a worker thread, playback, and the picture of a sound.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::core::{implement, Interface, BSTR, HSTRING};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, STGM_READ,
};

/// Every sound is brought to this rate. A microphone is one channel, the PC's sound two.
pub const RATE: u32 = 48_000;
/// AAC at 128 kbit/s for one channel (about 1 MB per minute), 192 for two.
fn aac_bytes_per_s(ch: usize) -> u32 {
    if ch == 1 { 16_000 } else { 24_000 }
}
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
    /// The sound of the speakers can't be recorded.
    NoPcSound,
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
    /// A microphone (None = the one Windows uses), and what to do with it.
    Mic(Option<String>, How),
    /// Only what the PC plays.
    Pc,
    /// A made-up tone, for tests and pictures of the window: no device is opened.
    Tone,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum How {
    /// As the microphone hears it. Windows and drivers otherwise "clean" the sound for calls: music counts as noise
    /// there, and what is left sounds like a telephone.
    #[default]
    Natural,
    /// The same, mixed with what the PC plays.
    WithPc,
    /// Cleaned up by Windows: good for speech in a noisy room.
    Voice,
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
                }
                if s2.frames.load(Ordering::SeqCst) == 0 || std::fs::metadata(&p2).is_ok_and(|m| m.len() == 0) {
                    let _ = std::fs::remove_file(&p2); // nothing was recorded or finalize left a 0-byte file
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
    ch: usize,
    frames: i64,
}

impl Writer {
    fn open(path: &Path, ch: usize) -> windows::core::Result<Writer> {
        let url = HSTRING::from(path.to_string_lossy().as_ref());
        let kind = |sub: &windows::core::GUID, per_s: u32| -> windows::core::Result<IMFMediaType> {
            // SAFETY: plain attribute setters on a new object.
            unsafe {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                t.SetGUID(&MF_MT_SUBTYPE, sub)?;
                t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
                t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, ch as u32)?;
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
            let stream = w.AddStream(&kind(&MFAudioFormat_AAC, aac_bytes_per_s(ch))?)?;
            let pcm = kind(&MFAudioFormat_PCM, RATE * 2 * ch as u32)?;
            pcm.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 2 * ch as u32)?;
            w.SetInputMediaType(stream, &pcm, None)?;
            w.BeginWriting()?;
            Ok(Writer { w, stream, ch, frames: 0 })
        }
    }

    fn write(&mut self, pcm: &[i16]) -> windows::core::Result<()> {
        if pcm.is_empty() {
            return Ok(());
        }
        let time = |f: i64| f * 10_000_000 / RATE as i64;
        let n = (pcm.len() / self.ch) as i64;
        let (t0, t1) = (time(self.frames), time(self.frames + n));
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
        self.frames += n;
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
    ch: usize,
    raw: bool,
}

impl Input {
    fn microphone(id: Option<&str>, natural: bool) -> windows::core::Result<Input> {
        // SAFETY: COM is ready on this thread; the id lives for the call.
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            // A microphone chosen earlier may be gone: use the one Windows uses then.
            let dev = id.and_then(|id| en.GetDevice(&HSTRING::from(id)).ok()).filter(|d| d.GetState().is_ok_and(|s| s == DEVICE_STATE_ACTIVE));
            let dev = match dev {
                Some(d) => d,
                None => en.GetDefaultAudioEndpoint(eCapture, eConsole)?,
            };
            if natural {
                match Self::open(&dev, 1, 0, true) {
                    Ok(i) => return Ok(i),
                    // Not every driver offers it. The normal way still works then.
                    Err(e) => crate::log::log(&format!("sound recorder: no unprocessed sound from this microphone (0x{:08X})", e.code().0)),
                }
            }
            Self::open(&dev, 1, 0, false)
        }
    }

    /// What the speakers get.
    fn pc() -> windows::core::Result<Input> {
        // SAFETY: COM is ready on this thread.
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            Self::open(&en.GetDefaultAudioEndpoint(eRender, eConsole)?, 2, AUDCLNT_STREAMFLAGS_LOOPBACK, false)
        }
    }

    unsafe fn open(dev: &IMMDevice, ch: u16, extra: u32, raw: bool) -> windows::core::Result<Input> {
        let block = 2 * ch;
        let fmt = WAVEFORMATEX { wFormatTag: 1, nChannels: ch, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * block as u32, nBlockAlign: block, wBitsPerSample: 16, cbSize: 0 };
        let client: IAudioClient2 = dev.Activate(CLSCTX_ALL, None)?;
        if raw {
            let p = AudioClientProperties {
                cbSize: std::mem::size_of::<AudioClientProperties>() as u32,
                bIsOffload: false.into(),
                eCategory: AudioCategory_Other,
                Options: AUDCLNT_STREAMOPTIONS_RAW,
            };
            client.SetClientProperties(&p)?;
        }
        let client: IAudioClient = client.cast()?;
        let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY | extra;
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 10_000_000, 0, &fmt, None)?;
        let capture: IAudioCaptureClient = client.GetService()?;
        Ok(Input { client, capture, ch: ch as usize, raw })
    }

    fn run(&self, on: bool) -> windows::core::Result<()> {
        // SAFETY: initialized client.
        unsafe { if on { self.client.Start() } else { self.client.Stop() } }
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
                    out.resize(out.len() + n as usize * self.ch, 0);
                } else {
                    out.extend_from_slice(std::slice::from_raw_parts(data as *const i16, n as usize * self.ch));
                }
                self.capture.ReleaseBuffer(n)?;
            }
        }
        Ok(())
    }
}

/// The PC's sound on its way into the mix. Windows delivers it only while something plays and not in step with the
/// microphone, so a short reserve is kept and gaps are filled with silence.
#[derive(Default)]
pub struct Reserve {
    q: std::collections::VecDeque<i16>,
    flowing: bool,
}

impl Reserve {
    /// 40 ms, two channels.
    const LOW: usize = RATE as usize / 25 * 2;
    /// More than 300 ms means the two clocks drifted apart or the PC was busy.
    const HIGH: usize = RATE as usize / 10 * 3 * 2;

    pub fn put(&mut self, pcm: &[i16]) {
        self.q.extend(pcm);
        if self.q.len() > Self::HIGH {
            let extra = self.q.len() - Self::LOW;
            self.q.drain(..extra);
        }
    }

    /// Exactly `frames` frames, two channels.
    pub fn take(&mut self, frames: usize, out: &mut Vec<i16>) {
        let want = frames * 2;
        self.flowing |= self.q.len() >= Self::LOW;
        let have = if self.flowing { want.min(self.q.len()) } else { 0 };
        out.extend(self.q.drain(..have));
        if have < want {
            self.flowing = false;
            out.resize(out.len() + want - have, 0);
        }
    }

    pub fn clear(&mut self) {
        *self = Reserve::default();
    }
}

/// Loud parts are rounded off instead of cut.
fn round_off(x: f32) -> i16 {
    let a = x.abs();
    let y = if a <= 0.8 { a } else { 0.8 + 0.2 * ((a - 0.8) / 0.2).tanh() };
    (y * x.signum() * 32767.0) as i16
}

/// One channel of voice over two channels of music.
pub fn mix(mic: &[i16], pc: &[i16], out: &mut Vec<i16>) {
    let f = |v: i16| v as f32 / 32768.0;
    out.extend(mic.iter().zip(pc.chunks_exact(2)).flat_map(|(&m, p)| [round_off(f(m) + f(p[0]) * 0.8), round_off(f(m) + f(p[1]) * 0.8)]));
}

/// Unprocessed microphones often sit a little off the middle line, which would click at every cut.
#[derive(Default)]
struct Middle {
    x: f32,
    y: f32,
}

impl Middle {
    fn run(&mut self, pcm: &mut [i16]) {
        for v in pcm {
            let x = *v as f32;
            self.y = x - self.x + 0.998 * self.y;
            self.x = x;
            *v = self.y.clamp(-32768.0, 32767.0) as i16;
        }
    }
}

fn record(path: &Path, from: &Source, s: &Shared) -> Result<(), Trouble> {
    let no_pc = |e: windows::core::Error| {
        crate::log::log(&format!("sound recorder: the PC's sound can't be recorded (0x{:08X})", e.code().0));
        Trouble::NoPcSound
    };
    let (mic, mut pc) = match from {
        Source::Mic(id, how) => {
            let mic = Input::microphone(id.as_deref(), *how != How::Voice).map_err(|e| trouble(&e))?;
            (Some(mic), if *how == How::WithPc { Some(Input::pc().map_err(no_pc)?) } else { None })
        }
        Source::Pc => (None, Some(Input::pc().map_err(no_pc)?)),
        Source::Tone => (None, None),
    };
    let ch = if pc.is_some() { 2 } else { 1 };
    let mut w = Writer::open(path, ch).map_err(|_| Trouble::File)?;
    if let Some(i) = &pc {
        i.run(true).map_err(no_pc)?;
    }
    if let Some(i) = &mic {
        i.run(true).map_err(|e| trouble(&e))?;
    }
    s.started.store(true, Ordering::SeqCst);
    let mut meter = Meter::default();
    let (mut pcm, mut voice, mut music, mut was_paused, mut tone) = (Vec::<i16>::new(), Vec::<i16>::new(), Vec::<i16>::new(), false, 0u64);
    let (mut reserve, mut middle) = (Reserve::default(), Middle::default());
    // Only the PC's sound: nothing arrives while the PC is silent, so the clock tells how much is due.
    let mut last = std::time::Instant::now();
    let mut due = 0.0f64;
    let mut end = Ok(());
    loop {
        let stop = s.stop.load(Ordering::SeqCst);
        if stop && w.frames == 0 {
            break;
        }
        let paused = s.paused.load(Ordering::SeqCst);
        if paused != was_paused {
            // Sound captured before the pause is still read below.
            if mic.as_ref().is_some_and(|i| i.run(!paused).is_err()) {
                end = Err(Trouble::Lost);
            }
            if let Some(i) = &pc {
                let _ = i.run(!paused);
            }
        }
        pcm.clear();
        voice.clear();
        music.clear();
        if let Some(i) = &pc {
            if i.read(&mut music).is_err() {
                // The output device changed or is gone. With a microphone the recording goes on.
                pc = None;
                if mic.is_none() {
                    end = Err(Trouble::NoPcSound);
                }
            }
            reserve.put(&music);
            music.clear();
        }
        let passed = last.elapsed().as_secs_f64();
        last = std::time::Instant::now();
        match (&mic, from) {
            (Some(i), Source::Mic(_, how)) => {
                if i.read(&mut voice).is_err() {
                    end = Err(Trouble::Lost);
                }
                if *how != How::Voice {
                    middle.run(&mut voice);
                }
                if ch == 2 {
                    reserve.take(voice.len(), &mut music);
                    mix(&voice, &music, &mut pcm);
                } else {
                    std::mem::swap(&mut pcm, &mut voice);
                }
            }
            (_, Source::Tone) if !paused => {
                for _ in 0..BAR {
                    let t = tone as f32 / RATE as f32;
                    let swell = 0.15 + 0.75 * (t * 1.7).sin().abs() * (0.6 + 0.4 * (t * 9.0).sin());
                    pcm.push(((t * 440.0 * std::f32::consts::TAU).sin() * swell * 32000.0) as i16);
                    tone += 1;
                }
            }
            (_, Source::Pc) if !paused => {
                due += passed * RATE as f64;
                let n = due as usize;
                due -= n as f64;
                reserve.take(n, &mut pcm);
            }
            _ => {}
        }
        if paused && !was_paused {
            reserve.clear();
        }
        was_paused = paused;
        if w.write(&pcm).is_err() {
            end = Err(Trouble::File);
        }
        meter.feed(&pcm, BAR * ch, &mut s.bars.lock().unwrap_or_else(|e| e.into_inner()));
        s.frames.store(w.frames as u64, Ordering::SeqCst);
        if stop || end.is_err() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    for i in [&mic, &pc].into_iter().flatten() {
        // Stopping a lost device only fails.
        let _ = i.run(false);
    }
    if w.finish().is_err() {
        return Err(Trouble::File);
    }
    end
}

/// Can this PC's microphone and speakers be opened that way? Nothing is recorded.
/// The answer says whether the microphone gives its sound unprocessed.
pub fn can_open(how: How) -> Result<bool, Trouble> {
    let _m = Media::start();
    let raw = Input::microphone(None, how != How::Voice).map_err(|e| trouble(&e))?.raw;
    if how == How::WithPc {
        Input::pc().map_err(|_| Trouble::NoPcSound)?;
    }
    Ok(raw)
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

/// Decode an audio file into 48 kHz 16-bit interleaved PCM `(samples, channels)` via Media Foundation.
fn decode_pcm_48k(path: &Path) -> Result<(Vec<i16>, usize), String> {
    let _m = Media::start();
    // SAFETY: Media Foundation reader used strictly on the calling thread; locked buffers unlocked cleanly.
    unsafe {
        let r = MFCreateSourceReaderFromURL(&HSTRING::from(path.to_string_lossy().as_ref()), None)
            .map_err(|_| "Could not open audio file".to_string())?;
        let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let _ = r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false);
        r.SetStreamSelection(stream, true).map_err(|_| "No audio stream found".to_string())?;

        // Probe native channel count (1 or 2) while standardizing to 48 kHz 16-bit PCM for Writer.
        let ch = r
            .GetNativeMediaType(stream, 0)
            .ok()
            .and_then(|mt| mt.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).ok())
            .map(|c| if c >= 2 { 2usize } else { 1usize })
            .unwrap_or(1);

        let want = MFCreateMediaType().map_err(|_| "Could not configure decoder".to_string())?;
        want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).map_err(|_| "Media type error".to_string())?;
        want.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).map_err(|_| "Media type error".to_string())?;
        want.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).map_err(|_| "Media type error".to_string())?;
        want.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE).map_err(|_| "Media type error".to_string())?;
        want.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, ch as u32).map_err(|_| "Media type error".to_string())?;
        r.SetCurrentMediaType(stream, None, &want).map_err(|_| "Unsupported audio format".to_string())?;

        let mut pcm = Vec::new();
        loop {
            let (mut flags, mut s) = (0u32, None);
            r.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut s))
                .map_err(|_| "Error reading audio samples".to_string())?;
            if let Some(b) = s.and_then(|s: IMFSample| s.ConvertToContiguousBuffer().ok()) {
                let (mut p, mut n) = (std::ptr::null_mut::<u8>(), 0u32);
                if b.Lock(&mut p, None, Some(&mut n)).is_ok() {
                    let slice = std::slice::from_raw_parts(p as *const i16, n as usize / 2);
                    pcm.extend_from_slice(slice);
                    let _ = b.Unlock();
                }
            }
            if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 | MF_SOURCE_READERF_ERROR.0) as u32 != 0 {
                break;
            }
        }
        if pcm.is_empty() {
            return Err("Audio file is empty".into());
        }
        Ok((pcm, ch))
    }
}

/// Write 16-bit PCM samples as a standard RIFF WAVE file.
fn write_wav(path: &Path, pcm: &[i16], rate: u32, ch: usize) -> Result<(), String> {
    use std::io::Write;
    let data_bytes = (pcm.len() * 2) as u32;
    let block_align = (ch * 2) as u16;
    let byte_rate = rate * block_align as u32;
    let mut f = std::io::BufWriter::new(std::fs::File::create(path).map_err(|_| "Could not create WAV file".to_string())?);
    let mut w = |b: &[u8]| f.write_all(b).map_err(|_| "Could not write WAV file".to_string());
    w(b"RIFF")?;
    w(&(36u32.saturating_add(data_bytes)).to_le_bytes())?;
    w(b"WAVE")?;
    w(b"fmt ")?;
    w(&16u32.to_le_bytes())?;
    w(&1u16.to_le_bytes())?;
    w(&(ch as u16).to_le_bytes())?;
    w(&rate.to_le_bytes())?;
    w(&byte_rate.to_le_bytes())?;
    w(&block_align.to_le_bytes())?;
    w(&16u16.to_le_bytes())?;
    w(b"data")?;
    w(&data_bytes.to_le_bytes())?;
    for &s in pcm {
        w(&s.to_le_bytes())?;
    }
    f.flush().map_err(|_| "Could not finalize WAV file".to_string())
}

/// Encode 48 kHz 16-bit PCM samples to M4A/AAC via Media Foundation `IMFSinkWriter`.
fn write_m4a(path: &Path, pcm: &[i16], ch: usize) -> Result<(), String> {
    let _m = Media::start();
    let mut w = Writer::open(path, ch).map_err(|_| "Could not initialize M4A encoder".to_string())?;
    let chunk = (RATE as usize / 10) * ch;
    for part in pcm.chunks(chunk.max(ch)) {
        w.write(part).map_err(|_| "Error encoding M4A audio".to_string())?;
    }
    w.finish().map_err(|_| "Could not finalize M4A file".to_string())
}

/// Peak-normalize PCM samples to -1.0 dB (`~0.891` full-scale) with soft limiting. Returns applied gain in dB.
fn normalize_pcm(pcm: &mut [i16]) -> f32 {
    let peak = pcm.iter().map(|&s| (s as i32).abs()).max().unwrap_or(0);
    if peak < 16 {
        return 0.0;
    }
    let target = 29_200.0f32; // -1 dBFS
    let gain = (target / peak as f32).clamp(0.25, 16.0);
    let db = 20.0 * gain.log10();
    for s in pcm.iter_mut() {
        let v = (*s as f32 / 32768.0) * gain;
        *s = round_off(v);
    }
    db
}

/// Trim `[start_sec, end_sec]` (optional), optionally auto-normalize, and export to M4A/AAC or WAV.
/// Returns `(saved_seconds, gain_db)`.
pub fn process_recording(
    src: &Path,
    trim: Option<(f64, f64)>,
    normalize: bool,
    as_wav: bool,
    out: &Path,
) -> Result<(f64, f32), String> {
    let (mut pcm, ch) = decode_pcm_48k(src)?;
    let total_frames = pcm.len() / ch.max(1);
    if let Some((a, b)) = trim {
        let f0 = ((a.max(0.0) * RATE as f64).round() as usize).min(total_frames);
        let f1 = ((b.max(a) * RATE as f64).round() as usize).min(total_frames);
        if f1 <= f0 + (RATE as usize / 20) {
            return Err("Trim selection is too short".into());
        }
        pcm = pcm[f0 * ch..f1 * ch].to_vec();
    }
    let gain_db = if normalize { normalize_pcm(&mut pcm) } else { 0.0 };
    if as_wav {
        write_wav(out, &pcm, RATE, ch)?;
    } else {
        write_m4a(out, &pcm, ch)?;
    }
    let secs = (pcm.len() / ch.max(1)) as f64 / RATE as f64;
    Ok((secs, gain_db))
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
