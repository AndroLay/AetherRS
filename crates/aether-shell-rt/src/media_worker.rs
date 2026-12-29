//! The GSMTC media worker on its own MTA thread.
//! Polling GSMTC on the UI thread missed changes (Spotify was playing, but its title never arrived), so a worker does
//! it:
//!
//! How it works:
//! - The thread `w12-media` (MTA) uses the typed calls `IAsyncOperation::get()`.
//! - The events CurrentSessionChanged, SessionsChanged, PlaybackInfoChanged, MediaPropertiesChanged and
//!   TimelinePropertiesChanged only set bits in `DIRTY` and wake the thread (SetEvent).
//! - Results go to the UI thread as a snapshot (`MediaSnap`) with WM_W12_MEDIAEV (joined: one message until the UI
//!   takes it). The cover is sent as bytes (decoded by WIC on the UI thread).
//! - Commands (previous, play/pause, next, seek) are queued by the UI and run on this thread.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::Mutex;

use windows::core::{IUnknown, Interface, PCWSTR};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Props,
};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, IStream, COINIT_MULTITHREADED};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};
use windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::state::WM_W12_MEDIAEV;
use crate::log::log;

/// The media state sent to the UI thread. Times are in 100 ns (WinRT TimeSpan/DateTime).
#[derive(Clone, Default, PartialEq)]
pub struct MediaSnap {
    pub has: bool,
    /// GSMTC PlaybackStatus: 0 Closed, 1 Opened, 2 Changing, 3 Stopped, 4 Playing, 5 Paused.
    pub status: i32,
    pub app: String,
    pub title: String,
    pub artist: String,
    /// Goes up with every new cover; 0 = no cover.
    pub art_seq: u32,
    pub tl_start: i64,
    pub tl_end: i64,
    pub tl_pos: i64,
    /// LastUpdatedTime (FILETIME in UTC, 100 ns since 1601).
    pub tl_upd: i64,
    pub can_prev: bool,
    pub can_next: bool,
    pub can_seek: bool,
}

/// A command from the UI.
#[derive(Clone, Copy)]
pub enum Cmd {
    Prev,
    Toggle,
    Next,
    /// A fraction 0..1 of the song's length.
    Seek(f32),
}

const D_SESSION: u32 = 1;
const D_PLAY: u32 = 2;
const D_PROPS: u32 = 4;
const D_TL: u32 = 8;
const D_CMD: u32 = 16;
/// The notch was shown or hidden.
const D_VIEW: u32 = 32;

/// Most log lines per process, so that boot.log doesn't grow (songs keep changing while music plays).
const LOG_MAX: u32 = 400;
/// Larger covers are ignored.
const ART_MAX: u64 = 8 << 20;

static RUNNING: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
static DIRTY: AtomicU32 = AtomicU32::new(0);
static WAKE: AtomicIsize = AtomicIsize::new(0);
static HWND_MSG: AtomicIsize = AtomicIsize::new(0);
/// The UI hasn't taken the new snapshot yet (WM_W12_MEDIAEV was sent).
static NEW: AtomicBool = AtomicBool::new(false);
static LOGS: AtomicU32 = AtomicU32::new(0);

static SNAP: Mutex<Option<MediaSnap>> = Mutex::new(None);
static ART: Mutex<Option<(u32, Vec<u8>)>> = Mutex::new(None);
static CMDS: Mutex<VecDeque<Cmd>> = Mutex::new(VecDeque::new());

fn mlog(msg: &str) {
    let n = LOGS.fetch_add(1, Ordering::Relaxed);
    if n < LOG_MAX {
        log(msg);
    } else if n == LOG_MAX {
        log("media: no more lines are logged");
    }
}

fn wake(bits: u32) {
    DIRTY.fetch_or(bits, Ordering::SeqCst);
    let h = WAKE.load(Ordering::SeqCst);
    if h != 0 {
        // SAFETY: h is an event from CreateEventW that is never closed while the process lives.
        let _ = unsafe { SetEvent(HANDLE(h as *mut c_void)) };
    }
}

/// Starts the worker when it isn't running. `true` when it runs afterwards.
pub fn start(msg: HWND) -> bool {
    if msg.0.is_null() {
        return false;
    }
    HWND_MSG.store(msg.0 as isize, Ordering::SeqCst);
    if RUNNING.swap(true, Ordering::SeqCst) {
        return true;
    }
    STOP.store(false, Ordering::SeqCst);
    if WAKE.load(Ordering::SeqCst) == 0 {
        // SAFETY: an auto-reset event without a name; the handle is kept as long as the process.
        match unsafe { CreateEventW(None, false, false, PCWSTR::null()) } {
            Ok(h) => WAKE.store(h.0 as isize, Ordering::SeqCst),
            Err(e) => {
                mlog(&format!("media: CreateEventW failed {:?}", e.code()));
                RUNNING.store(false, Ordering::SeqCst);
                return false;
            }
        }
    }
    let spawned = std::thread::Builder::new()
        .name("w12-media".into())
        .stack_size(512 * 1024)
        .spawn(worker_main);
    if spawned.is_err() {
        mlog("media: the worker thread could not be created");
        RUNNING.store(false, Ordering::SeqCst);
        return false;
    }
    true
}

/// Asks the worker to stop (doesn't wait). The worker removes its events before it ends.
pub fn stop() {
    STOP.store(true, Ordering::SeqCst);
    wake(0);
}

/// Queues a media command.
pub fn send(c: Cmd) {
    if let Ok(mut q) = CMDS.lock() {
        if q.len() < 16 {
            q.push_back(c);
        }
    }
    wake(D_CMD);
}

/// Takes the latest snapshot when there is a new one.
pub fn take() -> Option<MediaSnap> {
    if !NEW.swap(false, Ordering::SeqCst) {
        return None;
    }
    SNAP.lock().ok().and_then(|g| g.clone())
}

/// The cover's bytes for `seq` (None when a newer cover replaced it).
pub fn take_art(seq: u32) -> Option<Vec<u8>> {
    let g = ART.lock().ok()?;
    match g.as_ref() {
        Some((s, b)) if *s == seq => Some(b.clone()),
        _ => None,
    }
}

fn post() {
    let h = HWND_MSG.load(Ordering::SeqCst);
    if h == 0 {
        return;
    }
    // SAFETY: PostMessageW only uses the handle of the UI thread's message window; it fails when that is gone.
    let _ = unsafe { PostMessageW(Some(HWND(h as *mut c_void)), WM_W12_MEDIAEV, WPARAM(0), LPARAM(0)) };
}

fn now_ms() -> u64 {
    // SAFETY: no arguments; only reads the system's tick count.
    unsafe { GetTickCount64() }
}

fn worker_main() {
    // SAFETY: starts COM on this thread only; CoUninitialize below is its pair.
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    mlog(&format!("media: GSMTC worker started (MTA hr=0x{:08X})", hr.0 as u32));
    let mut w = Worker::default();
    w.run();
    w.unhook_all();
    mlog("media: GSMTC worker stopped");
    // SAFETY: the pair of CoInitializeEx at the start of this function.
    unsafe { CoUninitialize() };
    RUNNING.store(false, Ordering::SeqCst);
}

/// Fast FNV-1a 64-bit hash over thumbnail bytes to detect real art changes without locking on title/artist.
fn art_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    if h == 0 { 1 } else { h }
}

/// True when the GSMTC source app is a web browser (where switching videos/Shorts can briefly emit the previous
/// video's thumbnail bytes before the new page's cover finishes loading).
fn is_browser_app(app: &str) -> bool {
    let lo = app.to_ascii_lowercase();
    ["zen", "firefox", "chrome", "brave", "msedge", "edge", "opera", "vivaldi", "arc", "waterfox", "floorp", "librewolf"]
        .iter()
        .any(|k| lo.contains(k))
}

#[derive(Default)]
struct Worker {
    mgr: Option<Manager>,
    tok_cur: i64,
    tok_list: i64,
    sess: Option<Session>,
    sess_key: usize,
    tok_play: i64,
    tok_props: i64,
    tok_tl: i64,
    snap: MediaSnap,
    /// Content hash of the currently published cover (0 = empty / no cover).
    art_hash: u64,
    /// Last raw content hash returned by GSMTC `Thumbnail()` (0 when GSMTC returned None).
    last_raw_hash: u64,
    /// Content hash of the previous track's cover, rejected briefly after a track switch so browsers never flash or
    /// lock a stale thumbnail onto a new video/Short.
    stale_art_hash: u64,
    track_changed_ms: u64,
    /// Next short retry deadline (ms, 0 = none) for catching delayed browser cover art after a track switch.
    art_retry_at: u64,
    art_retries: u8,
    art_seq: u32,
    last_props: u64,
    mgr_fail_logged: bool,
    calm: crate::media_calm::Calm,
    noisy: bool,
}

/// The notch is on screen, so the position in the song matters.
static TL_HOT: AtomicBool = AtomicBool::new(false);

/// The UI calls this when the notch appears or hides: while it is visible, timeline events are handled at once
/// (lyrics, progress bar).
pub fn set_tl_hot(hot: bool) {
    if TL_HOT.swap(hot, Ordering::SeqCst) != hot && RUNNING.load(Ordering::SeqCst) {
        wake(D_VIEW);
    }
}

impl Worker {
    fn wait(&self, ms: u32) {
        let h = WAKE.load(Ordering::SeqCst);
        if h == 0 {
            std::thread::sleep(std::time::Duration::from_millis(ms as u64));
            return;
        }
        // SAFETY: h is an event that is valid as long as the process lives.
        let _ = unsafe { WaitForSingleObject(HANDLE(h as *mut c_void), ms) };
    }

    fn run(&mut self) {
        loop {
            if STOP.load(Ordering::SeqCst) {
                break;
            }
            if self.mgr.is_none() {
                if !self.open_manager() {
                    self.wait(5000);
                    continue;
                }
                DIRTY.fetch_or(D_SESSION | D_PROPS, Ordering::SeqCst);
            }
            let bits = DIRTY.swap(0, Ordering::SeqCst);
            self.refresh(bits);
            self.listen();
            let noisy = self.sess.is_some() && self.calm.noisy();
            if std::mem::replace(&mut self.noisy, noisy) != noisy {
                mlog(if noisy {
                    "media: the player keeps switching between playing and paused; looking every 2 s until it settles"
                } else {
                    "media: the player settled; listening to its events again"
                });
            }
            if STOP.load(Ordering::SeqCst) {
                break;
            }
            // Events are the main trigger; the time limit is only a safety net for a missed one.
            let mut timeout = if noisy {
                crate::media_calm::LOOK_MS
            } else if self.snap.status == 4 { 4000 } else { 20000 };
            if self.art_retry_at != 0 {
                let rem = self.art_retry_at.saturating_sub(now_ms());
                timeout = timeout.min(rem.max(30) as u32);
            }
            self.wait(timeout);
        }
    }

    fn open_manager(&mut self) -> bool {
        let m = match Manager::RequestAsync().and_then(|op| op.get()) {
            Ok(m) => m,
            Err(e) => {
                if !self.mgr_fail_logged {
                    mlog(&format!("media: RequestAsync failed hr=0x{:08X}; trying again every 5 s", e.code().0 as u32));
                    self.mgr_fail_logged = true;
                }
                return false;
            }
        };
        self.tok_cur = m
            .CurrentSessionChanged(&TypedEventHandler::new(|_, _| {
                wake(D_SESSION);
                Ok(())
            }))
            .unwrap_or(0);
        self.tok_list = m
            .SessionsChanged(&TypedEventHandler::new(|_, _| {
                wake(D_SESSION);
                Ok(())
            }))
            .unwrap_or(0);
        mlog(&format!(
            "media: GSMTC manager ready (session events={} list={})",
            self.tok_cur != 0,
            self.tok_list != 0
        ));
        self.mgr = Some(m);
        true
    }

    fn unhook_sess(&mut self) {
        if let Some(s) = self.sess.take() {
            if self.tok_play != 0 {
                let _ = s.RemovePlaybackInfoChanged(self.tok_play);
            }
            if self.tok_props != 0 {
                let _ = s.RemoveMediaPropertiesChanged(self.tok_props);
            }
            if self.tok_tl != 0 {
                let _ = s.RemoveTimelinePropertiesChanged(self.tok_tl);
            }
        }
        self.tok_play = 0;
        self.tok_props = 0;
        self.tok_tl = 0;
        self.sess_key = 0;
    }

    fn unhook_all(&mut self) {
        self.unhook_sess();
        if let Some(m) = self.mgr.take() {
            if self.tok_cur != 0 {
                let _ = m.RemoveCurrentSessionChanged(self.tok_cur);
            }
            if self.tok_list != 0 {
                let _ = m.RemoveSessionsChanged(self.tok_list);
            }
        }
    }

    fn hook_sess(&mut self, s: Session, key: usize) {
        self.tok_props = s
            .MediaPropertiesChanged(&TypedEventHandler::new(|_, _| {
                wake(D_PROPS);
                Ok(())
            }))
            .unwrap_or(0);
        let app = s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default();
        mlog(&format!(
            "media: active session app={} event props={}",
            app,
            self.tok_props != 0
        ));
        self.sess = Some(s);
        self.sess_key = key;
        self.listen();
    }

    /// Listen only to what is needed now. Every event is a call from another process, and browsers send the
    /// position many times a second: that one counts only while the notch shows it, and neither counts while the
    /// player flickers. The timed looks in `run` cover the rest.
    fn listen(&mut self) {
        let Some(s) = self.sess.clone() else {
            return;
        };
        let play = !self.calm.noisy();
        let line = play && TL_HOT.load(Ordering::SeqCst);
        if play && self.tok_play == 0 {
            self.tok_play = s
                .PlaybackInfoChanged(&TypedEventHandler::new(|_, _| {
                    wake(D_PLAY);
                    Ok(())
                }))
                .unwrap_or(0);
        } else if !play && self.tok_play != 0 {
            let _ = s.RemovePlaybackInfoChanged(self.tok_play);
            self.tok_play = 0;
        }
        if line && self.tok_tl == 0 {
            self.tok_tl = s
                .TimelinePropertiesChanged(&TypedEventHandler::new(|_, _| {
                    wake(D_TL);
                    Ok(())
                }))
                .unwrap_or(0);
        } else if !line && self.tok_tl != 0 {
            let _ = s.RemoveTimelinePropertiesChanged(self.tok_tl);
            self.tok_tl = 0;
        }
    }

    fn publish(&mut self, next: MediaSnap) {
        if next == self.snap {
            return;
        }
        self.snap = next;
        if let Ok(mut g) = SNAP.lock() {
            *g = Some(self.snap.clone());
        }
        if !NEW.swap(true, Ordering::SeqCst) {
            post();
        }
    }

    fn refresh(&mut self, bits: u32) {
        let Some(mgr) = self.mgr.clone() else {
            return;
        };
        // 1. The active session (checked every time: cheap, and it catches missed session events).
        let cur = mgr.GetCurrentSession().ok();
        let key = cur
            .as_ref()
            .and_then(|s| s.cast::<IUnknown>().ok())
            .map(|u| u.as_raw() as usize)
            .unwrap_or(0);
        let mut props_needed = (bits & (D_SESSION | D_PROPS)) != 0;
        let sess_changed = key != self.sess_key;
        if sess_changed {
            self.unhook_sess();
            self.calm.reset();
            if let Some(s) = cur {
                self.hook_sess(s, key);
            } else {
                mlog("media: no media session");
            }
            props_needed = true;
        }
        let Some(s) = self.sess.clone() else {
            if (bits & D_CMD) != 0 {
                if let Ok(mut q) = CMDS.lock() {
                    q.clear();
                }
            }
            self.art_hash = 0;
            self.last_raw_hash = 0;
            self.stale_art_hash = 0;
            self.art_retry_at = 0;
            self.art_retries = 0;
            if let Ok(mut g) = ART.lock() {
                *g = None;
            }
            self.publish(MediaSnap::default());
            return;
        };

        // 2. Commands from the UI (once the session is up to date).
        if (bits & D_CMD) != 0 {
            self.run_cmds(&s);
        }

        let mut next = self.snap.clone();
        next.has = true;
        next.app = s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default();

        // 3. State and controls.
        if let Ok(pi) = s.GetPlaybackInfo() {
            let raw = pi.PlaybackStatus().map(|v| v.0).unwrap_or(0);
            next.status = self.calm.see(raw, now_ms(), (bits & D_CMD) != 0);
            if let Ok(c) = pi.Controls() {
                next.can_prev = c.IsPreviousEnabled().unwrap_or(true);
                next.can_next = c.IsNextEnabled().unwrap_or(true);
                next.can_seek = c.IsPlaybackPositionEnabled().unwrap_or(false);
            }
        }

        // 4. Timeline.
        if let Ok(tl) = s.GetTimelineProperties() {
            next.tl_start = tl.StartTime().map(|v| v.Duration).unwrap_or(0);
            next.tl_end = tl.EndTime().map(|v| v.Duration).unwrap_or(0);
            next.tl_pos = tl.Position().map(|v| v.Duration).unwrap_or(0);
            next.tl_upd = tl.LastUpdatedTime().map(|v| v.UniversalTime).unwrap_or(0);
        }

        // 5. Title, artist, and content-hashed thumbnail:
        //    - Always clear stale art immediately on track/session switches or when Thumbnail() is empty.
        //    - Reject stale previous-video bytes on browsers (YouTube/Shorts) and do up to 3 bounded quick retries
        //      (140 -> 260 -> 450 ms, then stop = 0% idle CPU) so switching Video <-> Shorts never swaps covers.
        let t = now_ms();
        let retry_due = self.art_retry_at != 0 && t >= self.art_retry_at;
        if retry_due {
            self.art_retry_at = 0;
            props_needed = true;
        }
        if props_needed || next.title.is_empty() || t.wrapping_sub(self.last_props) > 30_000 {
            self.last_props = t;
            match s.TryGetMediaPropertiesAsync().and_then(|op| op.get()) {
                Ok(p) => {
                    next.title = p.Title().map(|h| h.to_string()).unwrap_or_default();
                    next.artist = p.Artist().map(|h| h.to_string()).unwrap_or_default();
                    let track_changed = sess_changed
                        || next.title != self.snap.title
                        || next.artist != self.snap.artist
                        || next.app != self.snap.app;

                    if track_changed {
                        self.stale_art_hash = self.last_raw_hash;
                        self.art_hash = 0;
                        self.track_changed_ms = t;
                        self.art_retries = 0;
                        self.art_retry_at = 0;
                        next.art_seq = 0;
                        if let Ok(mut g) = ART.lock() {
                            *g = None;
                        }
                    }

                    if next.title.is_empty() {
                        next.art_seq = 0;
                        self.art_hash = 0;
                        self.last_raw_hash = 0;
                        self.stale_art_hash = 0;
                        self.art_retry_at = 0;
                        self.art_retries = 0;
                        if let Ok(mut g) = ART.lock() {
                            *g = None;
                        }
                    } else {
                        let schedule_retry = |retries: &mut u8, retry_at: &mut u64| {
                            const DELAYS: [u64; 3] = [140, 260, 450];
                            if (*retries as usize) < DELAYS.len() {
                                *retry_at = t.saturating_add(DELAYS[*retries as usize]);
                                *retries += 1;
                            } else {
                                *retry_at = 0;
                            }
                        };
                        match read_art(&p) {
                            Some(bytes) => {
                                let h = art_hash(&bytes);
                                self.last_raw_hash = h;
                                let browser = is_browser_app(&next.app);
                                let same_artist = !next.artist.is_empty() && next.artist == self.snap.artist;
                                let elapsed = t.saturating_sub(self.track_changed_ms);
                                let is_stale = self.stale_art_hash != 0
                                    && h == self.stale_art_hash
                                    && (browser || !same_artist || elapsed < 650);
                                if is_stale {
                                    // Browser still returned the previous video's thumbnail; keep empty and re-check shortly.
                                    next.art_seq = 0;
                                    self.art_hash = 0;
                                    if let Ok(mut g) = ART.lock() {
                                        *g = None;
                                    }
                                    schedule_retry(&mut self.art_retries, &mut self.art_retry_at);
                                } else if h != self.art_hash || next.art_seq == 0 {
                                    self.art_seq = self.art_seq.wrapping_add(1).max(1);
                                    let n = bytes.len();
                                    if let Ok(mut g) = ART.lock() {
                                        *g = Some((self.art_seq, bytes));
                                    }
                                    next.art_seq = self.art_seq;
                                    self.art_hash = h;
                                    self.stale_art_hash = 0;
                                    self.art_retry_at = 0;
                                    self.art_retries = 0;
                                    mlog(&format!(
                                        "media: metadata changed app={} title_len={} artist_len={} status={} cover={} B",
                                        next.app,
                                        next.title.chars().count(),
                                        next.artist.chars().count(),
                                        next.status,
                                        n
                                    ));
                                } else {
                                    self.art_retry_at = 0;
                                }
                            }
                            None => {
                                // No thumbnail: always clear immediately (never keep last track's cover).
                                next.art_seq = 0;
                                self.art_hash = 0;
                                self.last_raw_hash = 0;
                                self.stale_art_hash = 0;
                                if let Ok(mut g) = ART.lock() {
                                    *g = None;
                                }
                                if track_changed {
                                    mlog(&format!(
                                        "media: metadata changed app={} title_len={} artist_len={} status={} cover=none",
                                        next.app,
                                        next.title.chars().count(),
                                        next.artist.chars().count(),
                                        next.status
                                    ));
                                }
                                if t.saturating_sub(self.track_changed_ms) < 1000 {
                                    schedule_retry(&mut self.art_retries, &mut self.art_retry_at);
                                } else {
                                    self.art_retry_at = 0;
                                }
                            }
                        }
                    }
                }
                Err(e) => mlog(&format!("media: TryGetMediaPropertiesAsync failed hr=0x{:08X}", e.code().0 as u32)),
            }
        }
        if next.status != self.snap.status {
            mlog(&format!("media: status {} -> {}", self.snap.status, next.status));
        }
        self.publish(next);
    }

    fn run_cmds(&mut self, s: &Session) {
        let cmds: Vec<Cmd> = match CMDS.lock() {
            Ok(mut q) => q.drain(..).collect(),
            Err(_) => return,
        };
        for c in cmds {
            let (name, r) = match c {
                Cmd::Prev => ("previous", s.TrySkipPreviousAsync().and_then(|o| o.get())),
                Cmd::Toggle => ("play/pause", s.TryTogglePlayPauseAsync().and_then(|o| o.get())),
                Cmd::Next => ("next", s.TrySkipNextAsync().and_then(|o| o.get())),
                Cmd::Seek(f) => {
                    let r = s.GetTimelineProperties().and_then(|tl| {
                        let s0 = tl.StartTime().map(|v| v.Duration).unwrap_or(0);
                        let e0 = tl.EndTime().map(|v| v.Duration).unwrap_or(0);
                        if e0 - s0 <= 10_000_000 {
                            return Ok(false);
                        }
                        let target = s0 + ((e0 - s0) as f64 * f.clamp(0.0, 1.0) as f64) as i64;
                        s.TryChangePlaybackPositionAsync(target).and_then(|o| o.get())
                    });
                    ("seek", r)
                }
            };
            match r {
                Ok(ok) => mlog(&format!("media: command {} accepted={}", name, ok)),
                Err(e) => mlog(&format!("media: command {} failed hr=0x{:08X}", name, e.code().0 as u32)),
            }
        }
        // The state after a command is read in the next step; PlaybackInfoChanged will come too.
    }
}

/// Reads the cover (PNG/JPEG bytes) from the media properties. None when there is none or on failure.
fn read_art(p: &Props) -> Option<Vec<u8>> {
    let r = p.Thumbnail().ok()?;
    let st = r.OpenReadAsync().ok()?.get().ok()?;
    let size = st.Size().ok()?;
    if size == 0 || size > ART_MAX {
        return None;
    }
    let unk: IUnknown = st.cast().ok()?;
    // SAFETY: unk is a valid IRandomAccessStream; the function wraps it as an IStream.
    let is: IStream = unsafe { CreateStreamOverRandomAccessStream(&unk).ok()? };
    let mut buf = vec![0u8; size as usize];
    let mut off = 0usize;
    while off < buf.len() {
        let mut got = 0u32;
        let rest = (buf.len() - off) as u32;
        // SAFETY: the pointer is inside `buf`, with `rest` bytes left.
        let hr = unsafe { is.Read(buf[off..].as_mut_ptr() as *mut c_void, rest, Some(&mut got)) };
        if hr.is_err() || got == 0 {
            break;
        }
        off += got as usize;
    }
    if off == 0 {
        return None;
    }
    buf.truncate(off);
    Some(buf)
}
