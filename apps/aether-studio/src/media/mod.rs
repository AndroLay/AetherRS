//! Media Player (`aethermedia.exe`): the AetherRS replacement for Windows Media Player / Movies & TV.
//!
//! Plays audio and video with Media Foundation (`IMFMediaEngine`, frame-server mode on our own D3D11 device),
//! draws its controls with Direct2D, keeps a play queue with shuffle and repeat, and publishes itself to the
//! system media controls (`SystemMediaTransportControls`) so media keys, the lock screen, and the AetherRS notch
//! can drive it. Shared plumbing (file handler registration, the `[apps] media` switch) lives in `aether_shell_core::programs::apps`.

mod commands;
pub mod dialogs;
mod draw;
pub use aether_shell_core::media::media_engine as engine;
pub mod extras;
pub use aether_shell_core::media::media_meta as meta;
mod menus;
mod mouse;
pub mod recent;
mod render;
mod smtc;
mod steady;
mod vblank;
mod win;

pub use meta::{AUDIO, VIDEO};
pub use win::run;

use std::path::PathBuf;
use std::time::Instant;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, KillTimer, SetTimer};

use engine::Engine;
use meta::TagCache;
use render::{inside, Gpu};

/// Height of the control bar, in DIPs.
pub const BAR: f32 = 104.0;
/// Width of the play queue panel, in DIPs.
pub const QUEUE_W: f32 = 360.0;
/// Height of one play queue row, in DIPs.
pub const ROW: f32 = 56.0;

pub const T_HIDE: usize = 1;
pub const T_TOAST: usize = 2;
pub const T_TIP: usize = 3;
/// Polls for the first video frame after loading or seeking while paused.
pub const T_FRAME: usize = 5;
/// Draws the frames while a menu or a dialog is open; otherwise only the sound went on.
pub const T_MODAL: usize = 6;

/// Playback speeds offered in the Speed menu.
pub const SPEEDS: [f64; 8] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MediaTab {
    All,
    Videos,
    Music,
    Recent,
    Folder(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    Seek,
    Shuffle,
    Prev,
    Play,
    Next,
    Repeat,
    Mute,
    Volume,
    Queue,
    Full,
    More,
    OpenFile,
    OpenFolder,
    Recent(usize),
    ClearRecent,
    Row(usize),
    QueueDel(usize),
    LibRow(usize),
    LibAdd(usize),
    LibFilter(u8),
    LibTab(MediaTab),
    LibAddFolder,
    LibRefresh,
    BackToLibrary,
    ResumeLast,
    QueueClear,
    CapMin,
    CapMax,
    CapClose,
    Content,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    Off,
    All,
    One,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Aspect {
    Fit,
    Fill,
    Wide16x9,
    Std4x3,
}

impl Aspect {
    pub fn label(self) -> &'static str {
        match self {
            Aspect::Fit => "Fit (Original)",
            Aspect::Fill => "Fill (Zoom)",
            Aspect::Wide16x9 => "16:9",
            Aspect::Std4x3 => "4:3",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Aspect::Fit => Aspect::Fill,
            Aspect::Fill => Aspect::Wide16x9,
            Aspect::Wide16x9 => Aspect::Std4x3,
            Aspect::Std4x3 => Aspect::Fit,
        }
    }
}

pub struct Player {
    pub hwnd: HWND,
    pub gpu: Gpu,
    pub eng: Option<Engine>,
    pub smtc: Option<smtc::Smtc>,
    /// Play queue in play order (shuffle reorders it; `unshuffled` keeps the order to go back to).
    pub queue: Vec<String>,
    unshuffled: Option<Vec<String>>,
    /// Index in `queue` of the current item.
    pub pos: usize,
    /// True once `queue[pos]` has been handed to the engine.
    pub loaded: bool,
    pub tags: TagCache,
    pub volume: f64,
    pub muted: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub rate: f64,
    /// Metadata of the current item is known (duration, video size).
    pub ready: bool,
    pub playing: bool,
    pub has_video: bool,
    pub vsize: (u32, u32),
    pub err: Option<String>,
    /// Seek to apply once the item has loaded (restored queue).
    pub pending_seek: Option<f64>,
    pub art: Option<ID2D1Bitmap1>,
    pub art_path: String,
    pub art_px: Option<meta::Art>,
    pub dark: bool,
    pub scale: f32,
    pub full: bool,
    pub mini: bool,
    pub aspect: Aspect,
    pub tb: Option<windows::Win32::UI::Shell::ITaskbarList3>,
    pub queue_open: bool,
    /// Recent files shown on the empty screen.
    pub recent: Vec<String>,
    pub queue_scroll: f32,
    pub lib_open: bool,
    pub lib_items: Vec<String>,
    pub lib_folders: Vec<(String, String, usize)>,
    pub lib_extra_folders: Vec<String>,
    pub lib_tab: MediaTab,
    pub lib_filter: u8, // 0=All, 1=Audio, 2=Video
    pub lib_scroll: f32,
    pub lib_grid_max_scroll: f32,
    pub lib_side_scroll: f32,
    pub lib_side_max_scroll: f32,
    pub lib_rect: D2D_RECT_F,
    pub lib_thumbs: std::collections::HashMap<String, ID2D1Bitmap1>,
    pub lib_thumb_lru: std::collections::VecDeque<String>,
    pub lib_thumbs_requested: std::collections::HashSet<String>,
    pub lib_thumbs_failed: std::collections::HashSet<String>,
    pub subs: Vec<extras::SubCue>,
    pub subs_on: bool,
    /// Subtitle timing offset in seconds (`Alt+Left` / `Alt+Right`).
    pub sub_offset: f64,
    /// Optional A-B loop points in seconds (`Shift+[`, `Shift+]`, `\`).
    pub loop_a: Option<f64>,
    pub loop_b: Option<f64>,
    pub hot: Option<Hit>,
    pub pressed: Option<Hit>,
    /// Slider being dragged (`Seek` or `Volume`) and the previewed fraction.
    pub drag: Option<(Hit, f64)>,
    pub mouse: (f32, f32),
    pub last_move: Instant,
    pub bar_hidden: bool,
    pub menu_open: bool,
    pub toast: Option<String>,
    pub tip: Option<Hit>,
    pub hits: Vec<(D2D_RECT_F, Hit)>,
    pub seek_track: D2D_RECT_F,
    pub vol_track: D2D_RECT_F,
    pub queue_rect: D2D_RECT_F,
    /// So a media key that arrives both as `WM_APPCOMMAND` and through the system media controls runs once.
    pub last_press: steady::LastPress,
    /// Who asked for the next pause, for the log.
    pub why: &'static str,
    pub late: steady::Late,
    /// Place of the last picture, in seconds.
    pub seen: f64,
    /// When the graphics card was started again.
    pub revived: Option<Instant>,
    /// The click that comes now brought the window to the front.
    pub raised: bool,
    rng: u64,
    awake: u32,
    /// Remaining `T_FRAME` polls.
    pub frame_wait: u8,
    /// The engine has a frame that was not drawn yet.
    pub fresh: bool,
    /// Something else runs the message loop: a menu, a dialog, or moving the window. Frames come from `T_MODAL` then.
    pub modal: bool,
}

impl Player {
    pub fn new(hwnd: HWND, gpu: Gpu, eng: Option<Engine>, dark: bool) -> Player {
        let vol = crate::reg::get_string(crate::reg::OUR_KEY, "MediaVolume").and_then(|s| s.parse::<u32>().ok()).unwrap_or(80);
        let repeat = match crate::reg::our_dword("MediaRepeat") {
            1 => Repeat::All,
            2 => Repeat::One,
            _ => Repeat::Off,
        };
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
        let p = Player {
            hwnd,
            gpu,
            eng,
            smtc: None,
            queue: Vec::new(),
            unshuffled: None,
            pos: 0,
            loaded: false,
            tags: TagCache::default(),
            volume: vol.min(100) as f64 / 100.0,
            muted: crate::reg::our_dword("MediaMuted") != 0,
            shuffle: crate::reg::our_dword("MediaShuffle") != 0,
            repeat,
            rate: 1.0,
            ready: false,
            playing: false,
            has_video: false,
            vsize: (0, 0),
            err: None,
            pending_seek: None,
            art: None,
            art_path: String::new(),
            art_px: None,
            dark,
            scale: 1.0,
            full: false,
            mini: false,
            aspect: Aspect::Fit,
            tb: None,
            queue_open: false,
            recent: recent::load(),
            queue_scroll: 0.0,
            lib_open: false,
            lib_items: Vec::new(),
            lib_folders: Vec::new(),
            lib_extra_folders: Vec::new(),
            lib_tab: MediaTab::All,
            lib_filter: 0,
            lib_scroll: 0.0,
            lib_grid_max_scroll: 0.0,
            lib_side_scroll: 0.0,
            lib_side_max_scroll: 0.0,
            lib_rect: D2D_RECT_F::default(),
            lib_thumbs: std::collections::HashMap::new(),
            lib_thumb_lru: std::collections::VecDeque::new(),
            lib_thumbs_requested: std::collections::HashSet::new(),
            lib_thumbs_failed: std::collections::HashSet::new(),
            subs: Vec::new(),
            subs_on: true,
            sub_offset: 0.0,
            loop_a: None,
            loop_b: None,
            hot: None,
            pressed: None,
            drag: None,
            mouse: (-1.0, -1.0),
            last_move: Instant::now(),
            bar_hidden: false,
            menu_open: false,
            toast: None,
            tip: None,
            hits: Vec::new(),
            seek_track: D2D_RECT_F::default(),
            vol_track: D2D_RECT_F::default(),
            queue_rect: D2D_RECT_F::default(),
            last_press: steady::LastPress::NONE,
            why: steady::NOBODY,
            late: steady::Late::default(),
            seen: 0.0,
            revived: None,
            raised: false,
            rng: seed | 1,
            awake: 0,
            frame_wait: 0,
            fresh: false,
            modal: false,
        };
        p.apply_volume();
        p
    }

    pub fn refresh_library(&mut self) {
        let (items, folders) = extras::scan_library_with_folders(&self.lib_extra_folders);
        self.lib_items = items;
        self.lib_folders = folders;
        self.lib_thumbs_failed.clear();
        if let MediaTab::Folder(fi) = self.lib_tab {
            if fi >= self.lib_folders.len() {
                self.lib_tab = MediaTab::All;
            }
        }
        self.redraw();
    }

    pub fn add_library_folder(&mut self, dir: String) {
        if !self.lib_extra_folders.iter().any(|f| f.eq_ignore_ascii_case(&dir)) {
            self.lib_extra_folders.push(dir);
        }
        self.refresh_library();
    }

    /// Returns `(optional_lib_index, path)` for the active Gallery tab.
    pub fn filtered_gallery_media(&self) -> Vec<(Option<usize>, String)> {
        match self.lib_tab {
            MediaTab::Recent => self
                .recent
                .iter()
                .map(|p| {
                    let li = self.lib_items.iter().position(|x| x.eq_ignore_ascii_case(p));
                    (li, p.clone())
                })
                .collect(),
            MediaTab::All => self.lib_items.iter().enumerate().map(|(i, p)| (Some(i), p.clone())).collect(),
            MediaTab::Videos => self
                .lib_items
                .iter()
                .enumerate()
                .filter(|(_, p)| meta::is_video_type(p))
                .map(|(i, p)| (Some(i), p.clone()))
                .collect(),
            MediaTab::Music => self
                .lib_items
                .iter()
                .enumerate()
                .filter(|(_, p)| !meta::is_video_type(p))
                .map(|(i, p)| (Some(i), p.clone()))
                .collect(),
            MediaTab::Folder(fi) => {
                let Some((_, fp, _)) = self.lib_folders.get(fi) else {
                    return Vec::new();
                };
                self.lib_items
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| {
                        std::path::Path::new(p)
                            .parent()
                            .is_some_and(|d| d.to_string_lossy().eq_ignore_ascii_case(fp))
                    })
                    .map(|(i, p)| (Some(i), p.clone()))
                    .collect()
            }
        }
    }

    pub fn on_media_thumb(&mut self, t: extras::MediaThumb) {
        if t.px.is_empty() || t.w == 0 || t.h == 0 {
            self.lib_thumbs_failed.insert(t.path);
            return;
        }
        self.lib_thumbs_failed.remove(&t.path);
        if let Some(bmp) = self.gpu.bitmap(&t.px, t.w, t.h) {
            self.lib_thumbs.insert(t.path.clone(), bmp);
            self.lib_thumb_lru.push_back(t.path);
            while self.lib_thumbs.len() > 120 {
                if let Some(old) = self.lib_thumb_lru.pop_front() {
                    self.lib_thumbs.remove(&old);
                    self.lib_thumbs_requested.remove(&old);
                } else {
                    break;
                }
            }
            if self.queue.is_empty() {
                self.redraw();
            }
        }
    }

    pub fn back_to_library(&mut self) {
        self.clear();
        if self.lib_items.is_empty() {
            self.refresh_library();
        }
        self.redraw();
    }

    pub fn redraw(&self) {
        // SAFETY: window owned by this thread.
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn client(&self) -> (f32, f32) {
        let mut r = RECT::default();
        // SAFETY: window owned by this thread.
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        (r.right as f32, r.bottom as f32)
    }

    pub fn timer(&self, id: usize, ms: u32) {
        // SAFETY: window owned by this thread.
        unsafe { SetTimer(Some(self.hwnd), id, ms, None) };
    }

    pub fn kill(&self, id: usize) {
        // SAFETY: window owned by this thread.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), id);
        }
    }

    pub fn current(&self) -> Option<&str> {
        self.queue.get(self.pos).map(|s| s.as_str())
    }

    /// Video is on screen (frames are drawn as they arrive).
    pub fn video_mode(&self) -> bool {
        self.loaded && self.has_video && self.err.is_none()
    }

    pub fn set_modal(&mut self, on: bool) {
        self.modal = on;
        if on {
            self.timer(T_MODAL, 10);
        } else {
            self.kill(T_MODAL);
        }
    }

    pub fn wants_frames(&self) -> bool {
        self.video_mode() && self.playing
    }

    pub fn time(&self) -> f64 {
        self.eng.as_ref().filter(|_| self.loaded).map(|e| e.time()).unwrap_or(0.0)
    }

    pub fn duration(&self) -> f64 {
        self.eng.as_ref().filter(|_| self.loaded).map(|e| e.duration()).unwrap_or(0.0)
    }

    pub fn say(&mut self, s: impl Into<String>) {
        self.toast = Some(s.into());
        self.timer(T_TOAST, 1500);
        self.redraw();
    }

    fn rand(&mut self) -> u64 {
        // xorshift64
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        x
    }

    /// Shuffle `queue` keeping `queue[pos]` first.
    fn shuffle_now(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        self.unshuffled = Some(self.queue.clone());
        let cur = self.queue.remove(self.pos.min(self.queue.len() - 1));
        for i in (1..self.queue.len()).rev() {
            let j = (self.rand() % (i as u64 + 1)) as usize;
            self.queue.swap(i, j);
        }
        self.queue.insert(0, cur);
        self.pos = 0;
    }

    fn unshuffle_now(&mut self) {
        let Some(orig) = self.unshuffled.take() else { return };
        let cur = self.current().map(str::to_string);
        let mut left = self.queue.clone();
        let mut out = Vec::with_capacity(left.len());
        for p in orig {
            if let Some(i) = left.iter().position(|x| *x == p) {
                out.push(left.remove(i));
            }
        }
        out.extend(left);
        self.queue = out;
        if let Some(c) = cur {
            self.pos = self.queue.iter().position(|x| *x == c).unwrap_or(0);
        }
    }

    /// Replace the queue and play `start` (an index into `paths`).
    pub fn set_queue(&mut self, paths: Vec<String>, start: usize, autoplay: bool) {
        if paths.is_empty() {
            return;
        }
        self.queue = paths;
        self.unshuffled = None;
        self.pos = start.min(self.queue.len() - 1);
        if self.shuffle {
            self.shuffle_now();
        }
        self.queue_scroll = 0.0;
        self.load(autoplay);
    }

    /// Add to the end of the queue; starts playing when nothing was queued.
    pub fn append(&mut self, paths: Vec<String>) {
        if paths.is_empty() {
            return;
        }
        let was_empty = self.queue.is_empty();
        if let Some(u) = self.unshuffled.as_mut() {
            u.extend(paths.iter().cloned());
        }
        self.queue.extend(paths);
        if was_empty {
            self.pos = 0;
            self.load(true);
        } else {
            self.redraw();
        }
    }

    /// Insert after the current item.
    pub fn play_next(&mut self, i: usize) {
        if i >= self.queue.len() || i == self.pos {
            return;
        }
        let item = self.queue.remove(i);
        if i < self.pos {
            self.pos -= 1;
        }
        self.queue.insert(self.pos + 1, item);
        self.redraw();
    }

    pub fn remove(&mut self, i: usize) {
        if i >= self.queue.len() {
            return;
        }
        let gone = self.queue.remove(i);
        if let Some(u) = self.unshuffled.as_mut() {
            if let Some(k) = u.iter().position(|x| *x == gone) {
                u.remove(k);
            }
        }
        if self.queue.is_empty() {
            self.clear();
            return;
        }
        if i < self.pos {
            self.pos -= 1;
        } else if i == self.pos {
            let was = self.playing;
            self.pos = self.pos.min(self.queue.len() - 1);
            self.load(was);
        }
        self.redraw();
    }

    pub fn clear(&mut self) {
        if let Some(e) = &self.eng {
            e.pause();
            e.close();
        }
        self.queue.clear();
        self.unshuffled = None;
        self.pos = 0;
        self.loaded = false;
        self.ready = false;
        self.playing = false;
        self.has_video = false;
        self.err = None;
        self.art = None;
        self.art_px = None;
        self.art_path.clear();
        self.loop_a = None;
        self.loop_b = None;
        self.sub_offset = 0.0;
        self.queue_scroll = 0.0;
        self.keep_awake();
        if let Some(s) = &self.smtc {
            s.clear();
        }
        self.redraw();
    }

    pub fn audio_tracks(&self) -> Vec<(u32, String, bool)> {
        self.eng.as_ref().map(|e| e.audio_tracks()).unwrap_or_default()
    }

    pub fn select_audio(&self, stream: u32) -> bool {
        self.eng.as_ref().is_some_and(|e| e.select_audio(stream))
    }

    /// Hand `queue[pos]` to the engine.
    pub fn load(&mut self, autoplay: bool) {
        let Some(path) = self.current().map(str::to_string) else { return };
        self.loaded = true;
        self.ready = false;
        self.err = None;
        self.has_video = meta::is_video_type(&path);
        self.vsize = (0, 0);
        self.gpu.framed = false;
        self.late.restart();
        self.subs = extras::find_sidecar_subtitles(&path);
        self.sub_offset = 0.0;
        self.loop_a = None;
        self.loop_b = None;
        self.playing = autoplay;
        if self.art_path != path {
            self.art = None;
            self.art_px = None;
            self.art_path = path.clone();
            meta::request_art(self.hwnd, path.clone(), 512);
        }
        match &self.eng {
            Some(e) => {
                e.set_loop(self.repeat == Repeat::One);
                if let Err(err) = e.open(&path, autoplay) {
                    self.err = Some(e.error_text(err.code().0));
                    self.playing = false;
                } else {
                    e.set_rate(self.rate);
                }
            }
            None => self.err = Some("Media Foundation isn't available on this PC, so nothing can be played.".into()),
        }
        let tags = self.tags.get(&path).clone();
        if let Some(s) = &self.smtc {
            s.display(&tags, self.has_video);
            s.status(self.playing, self.err.is_some());
            s.can_skip(self.pos > 0 || self.repeat == Repeat::All, self.pos + 1 < self.queue.len() || self.repeat == Repeat::All);
        }
        self.keep_awake();
        self.redraw();
    }

    /// The engine finished reading the file's header.
    pub fn on_loaded(&mut self) {
        let Some(e) = &self.eng else { return };
        self.ready = true;
        self.has_video = e.has_video();
        self.vsize = e.video_size().unwrap_or((0, 0));
        let d = e.duration();
        if let Some(t) = self.pending_seek.take() {
            if t > 0.0 && t < d {
                e.seek(t);
            }
        }
        if let Some(c) = self.current().map(str::to_string) {
            self.tags.set_duration(&c, d);
        }
        self.sync_timeline();
        self.keep_awake();
        self.want_frame();
        if self.video_mode() {
            self.last_move = Instant::now();
            self.timer(T_HIDE, 400);
        }
        self.redraw();
    }

    pub fn sync_timeline(&self) {
        let t = self.time();
        let d = self.duration();
        if let Some(s) = &self.smtc {
            s.timeline(t, d);
        }
        if let Some(tb) = &self.tb {
            use windows::Win32::UI::Shell::{TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED};
            unsafe {
                if !self.loaded || d <= 0.0 || self.err.is_some() {
                    let _ = tb.SetProgressState(self.hwnd, TBPF_NOPROGRESS);
                } else {
                    let _ = tb.SetProgressState(self.hwnd, if self.playing { TBPF_NORMAL } else { TBPF_PAUSED });
                    let cur = (t.clamp(0.0, d) * 1000.0) as u64;
                    let tot = (d * 1000.0).max(1.0) as u64;
                    let _ = tb.SetProgressValue(self.hwnd, cur, tot);
                }
            }
        }
    }

    pub fn set_playing(&mut self, on: bool) {
        self.playing = on;
        if let Some(s) = &self.smtc {
            s.status(on, self.err.is_some());
        }
        self.sync_timeline();
        self.keep_awake();
        if !on {
            self.bar_hidden = false;
            self.last_move = Instant::now();
            if self.video_mode() {
                self.timer(T_HIDE, 400);
            } else {
                self.kill(T_HIDE);
            }
        } else if self.video_mode() {
            self.timer(T_HIDE, 400);
        }
        self.redraw();
    }

    /// Keep the display on while a video plays and the PC awake while anything plays.
    pub fn keep_awake(&mut self) {
        let want = if self.playing && self.video_mode() {
            1
        } else if self.playing {
            2
        } else {
            0
        };
        if want == self.awake {
            return;
        }
        self.awake = want;
        let flags = match want {
            1 => ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED,
            2 => ES_CONTINUOUS | ES_SYSTEM_REQUIRED,
            _ => ES_CONTINUOUS,
        };
        // SAFETY: plain call; affects this thread only.
        unsafe { SetThreadExecutionState(flags) };
    }

    pub fn toggle_play(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        if !self.loaded || self.err.is_some() {
            self.load(true);
            return;
        }
        let Some(e) = &self.eng else { return };
        if e.ended() {
            e.seek(0.0);
            e.play();
        } else if e.paused() {
            e.play();
        } else {
            e.pause();
        }
    }

    pub fn play(&mut self) {
        if let Some(e) = self.eng.as_ref().filter(|_| self.loaded && self.err.is_none()) {
            if e.ended() {
                e.seek(0.0);
            }
            e.play();
        } else if !self.queue.is_empty() {
            self.load(true);
        }
    }

    pub fn pause(&mut self) {
        if let Some(e) = self.eng.as_ref().filter(|_| self.loaded) {
            e.pause();
        }
    }

    pub fn stop(&mut self) {
        if let Some(e) = self.eng.as_ref().filter(|_| self.loaded) {
            e.pause();
            e.seek(0.0);
        }
        self.set_playing(false);
    }

    /// Next item. `user` is false when the current item ended by itself.
    pub fn next(&mut self, user: bool) {
        if self.queue.is_empty() {
            return;
        }
        if self.pos + 1 < self.queue.len() {
            self.pos += 1;
            self.load(true);
        } else if self.repeat == Repeat::All || user {
            if self.shuffle && self.queue.len() > 2 {
                self.pos = self.rand() as usize % self.queue.len();
                self.shuffle_now();
            } else {
                self.pos = 0;
            }
            self.load(self.repeat == Repeat::All || self.playing);
        } else {
            // End of the queue: stay on the last item, back at its start.
            if let Some(e) = &self.eng {
                e.pause();
                e.seek(0.0);
            }
            self.set_playing(false);
        }
    }

    /// Restart the item when more than 3 seconds have played, else go to the previous one.
    pub fn prev(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        if self.time() > 3.0 || (self.pos == 0 && self.repeat != Repeat::All) {
            if let Some(e) = &self.eng {
                e.seek(0.0);
            }
            self.sync_timeline();
            self.redraw();
            return;
        }
        self.pos = if self.pos == 0 { self.queue.len() - 1 } else { self.pos - 1 };
        self.load(true);
    }

    pub fn seek_to(&mut self, t: f64) {
        let d = self.duration();
        if d <= 0.0 {
            return;
        }
        if let Some(e) = &self.eng {
            e.seek(t.clamp(0.0, (d - 0.05).max(0.0)));
        }
        self.late.restart();
        self.sync_timeline();
        self.want_frame();
        self.redraw();
    }

    /// A paused video only gets a new frame when asked: poll for it for up to a second.
    pub fn want_frame(&mut self) {
        if self.video_mode() && !self.playing {
            self.frame_wait = 30;
            self.timer(T_FRAME, 33);
        }
    }

    /// `T_FRAME`: paint once the engine has the frame, or give up.
    pub fn frame_tick(&mut self) -> bool {
        let fresh = self.take_frame();
        self.frame_wait = self.frame_wait.saturating_sub(1);
        if fresh || self.frame_wait == 0 || self.playing {
            self.frame_wait = 0;
            self.kill(T_FRAME);
        }
        fresh
    }

    pub fn seek_by(&mut self, dt: f64) {
        let t = self.time() + dt;
        self.seek_to(t);
        self.say(format!("{} / {}", meta::clock(t.clamp(0.0, self.duration())), meta::clock(self.duration())));
    }

    /// Enforce A-B loop boundaries during active playback.
    pub fn check_ab_loop(&mut self) {
        if !self.playing {
            return;
        }
        if let (Some(a), Some(b)) = (self.loop_a, self.loop_b) {
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            if hi - lo >= 0.25 {
                let t = self.time();
                if t >= hi {
                    self.seek_to(lo);
                }
            }
        }
    }

    fn apply_volume(&self) {
        if let Some(e) = &self.eng {
            e.set_volume(self.volume, self.muted);
        }
    }

    pub fn set_volume(&mut self, v: f64, toast: bool) {
        self.volume = (v.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        self.muted = false;
        self.apply_volume();
        let _ = crate::reg::set_string(crate::reg::OUR_KEY, "MediaVolume", &((self.volume * 100.0).round() as u32).to_string());
        let _ = crate::reg::set_our_dword("MediaMuted", 0);
        if toast {
            self.say(format!("Volume {}", (self.volume * 100.0).round()));
        } else {
            self.redraw();
        }
    }

    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        self.apply_volume();
        let _ = crate::reg::set_our_dword("MediaMuted", self.muted as u32);
        self.say(if self.muted { "Muted" } else { "Unmuted" });
    }

    pub fn toggle_shuffle(&mut self) {
        self.shuffle = !self.shuffle;
        if self.shuffle {
            self.shuffle_now();
        } else {
            self.unshuffle_now();
        }
        let _ = crate::reg::set_our_dword("MediaShuffle", self.shuffle as u32);
        self.say(if self.shuffle { "Shuffle on" } else { "Shuffle off" });
    }

    pub fn cycle_repeat(&mut self) {
        self.repeat = match self.repeat {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        };
        if let Some(e) = &self.eng {
            e.set_loop(self.repeat == Repeat::One);
        }
        let _ = crate::reg::set_our_dword(
            "MediaRepeat",
            match self.repeat {
                Repeat::Off => 0,
                Repeat::All => 1,
                Repeat::One => 2,
            },
        );
        if let Some(s) = &self.smtc {
            s.can_skip(self.pos > 0 || self.repeat == Repeat::All, self.pos + 1 < self.queue.len() || self.repeat == Repeat::All);
        }
        self.say(match self.repeat {
            Repeat::Off => "Repeat off",
            Repeat::All => "Repeat all",
            Repeat::One => "Repeat one",
        });
    }

    pub fn set_rate(&mut self, r: f64) {
        self.rate = r;
        if let Some(e) = &self.eng {
            e.set_rate(r);
        }
        self.say(if r == 1.0 { "Normal speed".to_string() } else { format!("Speed {r}x") });
    }

    /// Bar visible: hidden completely in Library when nothing is loaded (`0:00`), and auto-hidden
    /// over video after cursor idle (`FADE_AFTER_SECS` playing, `FADE_PAUSED_AFTER_SECS` paused)
    /// for 100% unobstructed playback and clean paused screenshots.
    pub fn bar_visible(&self) -> bool {
        !self.queue.is_empty() && !self.bar_hidden
    }

    pub fn poke(&mut self) {
        self.last_move = Instant::now();
        if self.bar_hidden {
            self.bar_hidden = false;
            self.redraw();
        }
        if self.video_mode() {
            self.timer(T_HIDE, 400);
        } else {
            self.kill(T_HIDE);
        }
    }

    /// Called by `T_HIDE`: fade the video HUD after cursor idle (`FADE_AFTER_SECS` while playing,
    /// `FADE_PAUSED_AFTER_SECS` while paused so paused frames can be screenshotted cleanly).
    pub fn hide_tick(&mut self) {
        if !self.video_mode() {
            self.kill(T_HIDE);
            if self.bar_hidden {
                self.bar_hidden = false;
                self.redraw();
            }
            return;
        }
        let over_bar = {
            let (_, h) = self.client();
            self.mouse.1 >= h - BAR * self.scale && self.mouse.1 <= h
        };
        let held = self.queue_open || self.lib_open || self.menu_open || self.drag.is_some() || over_bar;
        let hide = fade_due(self.last_move.elapsed().as_secs_f32(), self.playing, held);
        if hide != self.bar_hidden {
            self.bar_hidden = hide;
            if hide {
                self.kill(T_HIDE);
                if self.mouse.0 >= 0.0 {
                    // Hide a stationary pointer over the video frame immediately (WM_SETCURSOR only fires on move).
                    unsafe { windows::Win32::UI::WindowsAndMessaging::SetCursor(None) };
                }
            }
            self.redraw();
        }
    }

    pub fn hit_at(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits.iter().rev().find(|(r, _)| inside(r, x, y)).map(|(_, h)| *h)
    }

    /// Fraction along a slider track for mouse x.
    pub fn frac(track: &D2D_RECT_F, x: f32) -> f64 {
        let w = (track.right - track.left).max(1.0);
        ((x - track.left) / w).clamp(0.0, 1.0) as f64
    }

    pub fn scroll_queue(&mut self, dy: f32) {
        let s = self.scale;
        let rows_h = self.queue.len() as f32 * ROW * s;
        let view_h = (self.queue_rect.bottom - self.queue_rect.top - 64.0 * s).max(0.0);
        self.queue_scroll = (self.queue_scroll + dy).clamp(0.0, (rows_h - view_h).max(0.0));
        self.redraw();
    }

    /// Scroll so the current item is visible when the queue opens.
    pub fn reveal_current(&mut self) {
        let s = self.scale;
        let view_h = (self.client().1 - BAR * s - 64.0 * s).max(ROW * s);
        let y = self.pos as f32 * ROW * s;
        if y < self.queue_scroll || y + ROW * s > self.queue_scroll + view_h {
            self.queue_scroll = (y - view_h / 2.0).max(0.0);
        }
    }

    pub fn set_art(&mut self, a: meta::Art) {
        if a.path != self.art_path {
            return;
        }
        self.art = if a.w > 0 { self.gpu.bitmap(&a.px, a.w, a.h) } else { None };
        if let Some(s) = &self.smtc {
            s.thumbnail(if a.w > 0 { Some(&a) } else { None });
        }
        self.art_px = (a.w > 0).then_some(a);
        self.redraw();
    }

    pub fn on_error(&mut self, hr: i32) {
        if !self.loaded {
            // The engine reports the cleared source as an error.
            return;
        }
        let text = self.eng.as_ref().map(|e| e.error_text(hr)).unwrap_or_else(|| "This file can't be played.".into());
        self.err = Some(text);
        self.playing = false;
        self.ready = false;
        if let Some(s) = &self.smtc {
            s.status(false, true);
        }
        self.keep_awake();
        self.redraw();
    }
}

/// Where the play queue is kept between runs.
fn queue_file() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("AetherRS").join("Media Player").join("queue.txt"))
}

/// Idle time before the video HUD fades while a video plays.
pub const FADE_AFTER_SECS: f32 = 1.5;

/// Idle time before the video HUD fades while a video is paused (for clean screenshots).
pub const FADE_PAUSED_AFTER_SECS: f32 = 3.0;

/// True when the video HUD should fade: the pointer has been idle long enough (`FADE_AFTER_SECS`
/// while playing, `FADE_PAUSED_AFTER_SECS` while paused), and no open popup, drag or pointer over
/// the bar keeps it visible.
pub fn fade_due(idle_secs: f32, playing: bool, held: bool) -> bool {
    let after = if playing { FADE_AFTER_SECS } else { FADE_PAUSED_AFTER_SECS };
    !held && idle_secs >= after
}

/// Save the queue, the current item, and its position (first lines: `pos`, `seconds`; then one path per line).
pub fn save_queue(p: &Player) {
    let Some(f) = queue_file() else { return };
    if p.queue.is_empty() {
        let _ = std::fs::remove_file(&f);
        return;
    }
    let mut s = format!("{}\n{:.1}\n", p.pos, p.time());
    for q in &p.queue {
        s.push_str(q);
        s.push('\n');
    }
    aether_core::save::keep(&f, s);
}

/// The saved queue, current index, and position; files that no longer exist are dropped.
pub fn load_queue() -> Option<(Vec<String>, usize, f64)> {
    let s = std::fs::read_to_string(queue_file()?).ok()?;
    let mut lines = s.lines();
    let pos: usize = lines.next()?.trim().parse().ok()?;
    let t: f64 = lines.next()?.trim().parse().ok()?;
    let all: Vec<&str> = lines.filter(|l| !l.trim().is_empty()).collect();
    let cur = all.get(pos).map(|s| s.to_string());
    let list: Vec<String> = all.into_iter().filter(|l| l.contains("://") || std::path::Path::new(l).exists()).map(str::to_string).collect();
    if list.is_empty() {
        return None;
    }
    let (idx, t) = match cur.and_then(|c| list.iter().position(|x| *x == c)) {
        Some(i) => (i, t),
        None => (0, 0.0),
    };
    Some((list, idx, t))
}
