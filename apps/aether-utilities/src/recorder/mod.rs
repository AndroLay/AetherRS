//! AetherRS Sound Recorder (`aetherrecorder.exe`), laid out like the Windows 11 app: recordings on the left with the
//! red button below them, the chosen or running recording on the right.
//!
//! Keys: Ctrl+R record, Space play or pause, Esc stop, Left/Right 5 seconds, Up/Down other recording, F2 rename,
//! Delete Recycle Bin. `--folder=<dir>` uses another folder, `--no-hw` a made-up tone and no sound (for tests).

pub mod audio;
pub mod files;

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{BeginPaint, ClientToScreen, EndPaint, InvalidateRect, HDC, PAINTSTRUCT};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use aether_core::uia::Role;
use crate::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, restore_window, save_window, settings_msg, want_dark};
use crate::lang::keep;
use crate::wide::{pcw, to_wide_z};
use audio::{Player, Recording, Source, Trouble, Wave};
use files::{fit, time_text, Item};

const CLASS: &str = "AetherRSRecorder";
const REG_WINDOW: &str = "RecorderWindow";
const REG_MIC: &str = "RecorderMic";
/// What to record: a number of `MODES`.
const REG_MODE: &str = "RecorderMode";
/// Menu text and the short one on the button.
const MODES: [(&str, &str); 4] = [
    ("Natural sound, for music and singing", "Natural"),
    ("Microphone and the PC's sound, for karaoke", "With PC sound"),
    ("Voice, without background noise", "Voice"),
    ("Only the PC's sound", "PC sound"),
];
const TICK: usize = 1;
/// A worker has news in `Inbox`.
const WM_NEWS: u32 = WM_APP + 1;

const LIST_W: f32 = 280.0;
const ROW_H: f32 = 58.0;
/// Room below the list for the microphone and the red button.
const FOOT_H: f32 = 132.0;
const SPEEDS: [f64; 5] = [0.5, 1.0, 1.25, 1.5, 2.0];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Row(usize),
    Record,
    PauseRecording,
    StopRecording,
    Mic,
    Play,
    Back,
    Forward,
    Speed,
    Wave,
    Rename,
    Delete,
    Folder,
    MicSettings,
    AddMarker,
    MarkerJump(usize),
    TrimIn,
    TrimOut,
    TrimClear,
    SaveTrim,
    Normalize,
    ExportAlt,
}

/// Results of the workers, taken over by the window.
#[derive(Default)]
struct Inbox {
    lengths: Vec<(PathBuf, f64)>,
    wave: Option<(u64, Option<Wave>)>,
}

struct Fonts {
    scale: f32,
    title: Font,
    clock: Font,
    body: Font,
    small: Font,
    mono_sm: Font,
    pill: Font,
    center: Font,
    icon: Font,
    icon_big: Font,
}

impl Fonts {
    fn new(s: f32) -> Fonts {
        let text = |size, weight, center| Font::new("Segoe UI Variable Text", size, weight, center, s);
        let icon = |size| Font::new("Segoe Fluent Icons", size, 400, true, s);
        Fonts {
            scale: s,
            title: Font::new("Segoe UI Variable Display", 22.0, 600, false, s),
            clock: Font::new("Cascadia Mono", 40.0, 600, true, s),
            body: text(14.0, 500, false),
            small: text(12.0, 400, false),
            mono_sm: Font::new("Cascadia Mono", 11.5, 500, false, s),
            pill: text(11.5, 600, true),
            center: text(13.0, 500, true),
            icon: icon(16.0),
            icon_big: icon(22.0),
        }
    }
}

/// Shown when the recordings go to the other folder.
pub const BLOCKED: &str = "Windows Security protects your Documents folder. Recordings are saved in the AetherRS folder instead.";

struct App {
    h: HWND,
    dir: PathBuf,
    /// Second choice, see `files::spare_folder`.
    spare: Option<PathBuf>,
    /// The last recording went there.
    in_spare: bool,
    /// `--no-hw`: tone instead of the microphone, silent playback.
    test: bool,
    dark: bool,
    scale: f32,
    w: f32,
    ht: f32,
    fonts: Fonts,
    items: Vec<Item>,
    sel: Option<usize>,
    scroll: f32,
    rec: Option<Recording>,
    /// The recording was told to stop and its file is being completed.
    saving: bool,
    /// Close the window when the file is complete.
    closing: bool,
    player: Option<Player>,
    /// File that is open in the player.
    loaded: Option<PathBuf>,
    /// Position while the player has no file: where playing begins.
    at: f64,
    speed: usize,
    wave: Option<Wave>,
    wave_bad: bool,
    /// Timestamp markers (in seconds) for the currently selected or running recording.
    markers: Vec<f64>,
    rec_markers: Vec<f64>,
    /// Optional waveform trim range `(start_sec, end_sec)`.
    trim_in: Option<f64>,
    trim_out: Option<f64>,
    /// Number of the last wave asked for; older workers give up.
    job: Arc<AtomicU64>,
    inbox: Arc<Mutex<Inbox>>,
    mic: Option<String>,
    /// Entry of `MODES`.
    mode: usize,
    /// Message above the red button, and whether it offers the microphone settings.
    note: Option<(String, bool)>,
    hover: Option<Hit>,
    cap_hot: Option<aether_ui::caption::CaptionButton>,
    drag: bool,
    tracking: bool,
    ticking: bool,
    hits: Vec<(Rect, Hit)>,
    msg_settings: u32,
}

thread_local! {
    static APP: RefCell<Option<Box<App>>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(|a| f(a))))
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn rc(l: f32, t: f32, r: f32, b: f32) -> Rect {
    Rect { left: l, top: t, right: r, bottom: b }
}

fn inside(r: &Rect, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// What to tell when a recording did not work, and whether the microphone settings help.
pub fn trouble_text(t: Trouble, kept: bool) -> (&'static str, bool) {
    match t {
        Trouble::NoMicrophone => ("No microphone found. Connect one and try again.", false),
        Trouble::NotAllowed => ("Windows doesn't let desktop apps use the microphone.", true),
        Trouble::Lost if kept => ("The microphone was disconnected. The recording until then is saved.", false),
        Trouble::Lost => ("The microphone was disconnected.", false),
        Trouble::File => ("The recording couldn't be saved. The drive may be full or the folder protected.", false),
        Trouble::NoPcSound => ("The PC's sound couldn't be recorded. Check the output device in Windows.", false),
        Trouble::Other(_) => ("The microphone couldn't be started. Another app may be using it.", false),
    }
}

impl App {
    fn redraw(&self) {
        // SAFETY: our window.
        let _ = unsafe { InvalidateRect(Some(self.h), None, false) };
    }

    fn recording(&self) -> bool {
        self.rec.is_some()
    }

    fn item(&self) -> Option<&Item> {
        self.items.get(self.sel?)
    }

    fn playing(&self) -> bool {
        self.player.as_ref().is_some_and(|p| self.loaded.is_some() && p.playing())
    }

    /// The timer only runs while something moves.
    fn sync_timer(&mut self) {
        let want = self.recording() || self.playing();
        if want != self.ticking {
            self.ticking = want;
            // SAFETY: timer of our window.
            unsafe {
                if want {
                    SetTimer(Some(self.h), TICK, 40, None);
                } else {
                    let _ = KillTimer(Some(self.h), TICK);
                }
            }
        }
    }

    /// Read the folder again and keep the chosen recording.
    fn refresh(&mut self, choose: Option<PathBuf>) {
        let want = choose.or_else(|| self.item().map(|i| i.path.clone()));
        let mut new = files::list_all(&self.dir, self.spare.as_deref());
        for n in &mut new {
            n.seconds = self.items.iter().find(|o| o.path == n.path && o.when == n.when).and_then(|o| o.seconds);
        }
        let changed = new.len() != self.items.len() || new.iter().zip(&self.items).any(|(a, b)| a.path != b.path || a.when != b.when);
        self.items = new;
        let sel = want.and_then(|p| self.items.iter().position(|i| i.path == p)).or(if self.items.is_empty() { None } else { Some(0) });
        let other = sel.map(|i| &self.items[i].path) != self.sel_path().as_ref();
        self.sel = sel;
        if other || changed {
            self.show_selected();
        }
        self.ask_lengths();
    }

    /// The file whose picture is shown or being read.
    fn sel_path(&self) -> Option<PathBuf> {
        self.loaded.clone()
    }

    fn ask_lengths(&self) {
        let todo: Vec<PathBuf> = self.items.iter().filter(|i| i.seconds.is_none()).map(|i| i.path.clone()).collect();
        if todo.is_empty() {
            return;
        }
        let (inbox, h) = (self.inbox.clone(), self.h.0 as isize);
        let _ = std::thread::Builder::new().name("lengths".into()).spawn(move || {
            audio::lengths(&todo, |p, s| {
                inbox.lock().unwrap_or_else(|e| e.into_inner()).lengths.push((p.to_path_buf(), s));
                // SAFETY: a closed window makes the call fail, which ends the work.
                unsafe { PostMessageW(Some(HWND(h as *mut _)), WM_NEWS, WPARAM(0), LPARAM(0)) }.is_ok()
            });
        });
    }

    /// Another recording was chosen: open it, stopped at its beginning, and read its picture.
    fn show_selected(&mut self) {
        let n = self.job.fetch_add(1, Ordering::SeqCst) + 1;
        (self.at, self.wave, self.wave_bad, self.drag) = (0.0, None, false, false);
        self.trim_in = None;
        self.trim_out = None;
        if let Some(p) = &self.player {
            p.close();
        }
        self.loaded = None;
        let Some(path) = self.item().map(|i| i.path.clone()) else {
            self.markers.clear();
            self.sync_timer();
            return;
        };
        self.markers = files::load_markers(&path);
        if self.player.is_none() {
            self.player = Player::new().ok();
        }
        if let Some(p) = &self.player {
            if p.open(&path) {
                p.mute(self.test);
                p.speed(SPEEDS[self.speed]);
            }
        }
        self.loaded = Some(path.clone());
        let (inbox, job, h) = (self.inbox.clone(), self.job.clone(), self.h.0 as isize);
        let _ = std::thread::Builder::new().name("wave".into()).spawn(move || {
            let w = audio::wave(&path, || job.load(Ordering::SeqCst) == n);
            if job.load(Ordering::SeqCst) == n {
                inbox.lock().unwrap_or_else(|e| e.into_inner()).wave = Some((n, w));
                // SAFETY: a closed window makes the call fail.
                let _ = unsafe { PostMessageW(Some(HWND(h as *mut _)), WM_NEWS, WPARAM(0), LPARAM(0)) };
            }
        });
        self.sync_timer();
    }

    fn news(&mut self) {
        let got = std::mem::take(&mut *self.inbox.lock().unwrap_or_else(|e| e.into_inner()));
        for (p, s) in got.lengths {
            if let Some(i) = self.items.iter_mut().find(|i| i.path == p) {
                i.seconds = Some(s);
            }
        }
        if let Some((n, w)) = got.wave {
            if n == self.job.load(Ordering::SeqCst) {
                self.wave_bad = w.is_none();
                self.wave = w;
            }
        }
        self.redraw();
    }

    fn total(&self) -> f64 {
        self.wave.as_ref().map(|w| w.seconds).or(self.item().and_then(|i| i.seconds)).unwrap_or(0.0)
    }

    fn position(&self) -> f64 {
        match &self.player {
            Some(p) if self.loaded.is_some() && !self.drag => p.time().clamp(0.0, self.total().max(0.0)),
            _ => self.at,
        }
    }

    fn seek(&mut self, t: f64) {
        let t = t.clamp(0.0, self.total());
        self.at = t;
        if let Some(p) = &self.player {
            p.seek(t);
        }
        self.redraw();
    }

    fn play_pause(&mut self) {
        if self.recording() || self.sel.is_none() {
            return;
        }
        if let Some(p) = &self.player {
            if p.playing() {
                p.pause();
            } else {
                if p.ended() || p.time() + 0.05 >= self.total() {
                    p.seek(0.0);
                }
                p.play();
            }
        }
        self.sync_timer();
        self.redraw();
    }

    fn select(&mut self, i: usize) {
        if i < self.items.len() && !self.recording() && self.sel != Some(i) {
            self.sel = Some(i);
            self.show_selected();
            let (top, view) = (i as f32 * ROW_H, self.view_h());
            self.scroll = self.scroll.min(top).max(top + ROW_H - view).max(0.0);
            self.redraw();
        }
    }

    fn view_h(&self) -> f32 {
        (self.ht - 82.0 - FOOT_H).max(ROW_H)
    }

    fn start_recording(&mut self) {
        if self.recording() {
            return;
        }
        if let Some(p) = &self.player {
            p.pause();
        }
        self.note = None;
        let Some(to) = files::place(&self.dir, self.spare.as_deref()) else {
            crate::log::log(&format!("sound recorder: no folder can be written ({})", self.dir.display()));
            self.note = Some((trouble_text(Trouble::File, false).0.into(), false));
            return self.redraw();
        };
        self.in_spare = to != self.dir;
        if self.in_spare {
            self.note = Some((BLOCKED.into(), false));
        }
        let from = if self.test {
            Source::Tone
        } else {
            match self.mode {
                3 => Source::Pc,
                m => Source::Mic(self.mic.clone(), [audio::How::Natural, audio::How::WithPc, audio::How::Voice][m.min(2)]),
            }
        };
        self.rec = Some(Recording::start(&files::free_name(&to), from));
        self.rec_markers.clear();
        self.saving = false;
        self.sync_timer();
        self.redraw();
    }

    fn add_marker(&mut self) {
        if let Some(r) = &self.rec {
            if r.running() && !self.saving {
                let t = r.seconds();
                self.rec_markers.push(t);
                self.redraw();
            }
            return;
        }
        let Some(path) = self.item().map(|i| i.path.clone()) else { return };
        let t = self.position();
        if !self.markers.iter().any(|&m| (m - t).abs() < 0.25) {
            self.markers.push(t);
            self.markers.sort_by(|a, b| a.total_cmp(b));
            files::save_markers(&path, &self.markers);
            self.note = Some((format!("Marker added at {}", time_text(t)), false));
            self.redraw();
        }
    }

    fn jump_marker(&mut self, dir: i32) {
        if self.recording() || self.markers.is_empty() {
            return;
        }
        let cur = self.position();
        let target = if dir > 0 {
            self.markers.iter().copied().find(|&m| m > cur + 0.15).or_else(|| self.markers.first().copied())
        } else {
            self.markers.iter().rev().copied().find(|&m| m < cur - 0.15).or_else(|| self.markers.last().copied())
        };
        if let Some(t) = target {
            self.seek(t);
        }
    }

    fn trim_range(&self) -> Option<(f64, f64)> {
        let total = self.total();
        if total <= 0.1 {
            return None;
        }
        if self.trim_in.is_none() && self.trim_out.is_none() {
            return None;
        }
        let a = self.trim_in.unwrap_or(0.0).clamp(0.0, total);
        let b = self.trim_out.unwrap_or(total).clamp(0.0, total);
        if b > a + 0.05 { Some((a, b)) } else { Some((b, a)) }
    }

    fn stop_recording(&mut self) {
        if let Some(r) = &self.rec {
            r.stop();
            self.saving = true;
            self.redraw();
        }
    }

    fn pause_recording(&mut self) {
        if let Some(r) = self.rec.as_ref().filter(|r| r.running() && !self.saving) {
            r.pause(!r.paused());
            self.redraw();
        }
    }

    /// Timer: follow the recording or the playback. True = the window may close now.
    fn tick(&mut self) -> bool {
        if self.rec.as_ref().is_some_and(|r| r.ended()) {
            if let Some(r) = self.rec.take() {
                let kept = r.seconds() > 0.0;
                if let Some(t) = r.trouble() {
                    crate::log::log(&format!("sound recorder: {t:?} after {:.1} s", r.seconds()));
                    let (s, set) = trouble_text(t, kept);
                    self.note = Some((s.into(), set));
                }
                self.saving = false;
                if kept && !self.rec_markers.is_empty() {
                    files::save_markers(&r.path, &self.rec_markers);
                }
                self.rec_markers.clear();
                self.scroll = 0.0;
                self.refresh(kept.then(|| r.path.clone()));
            }
            if self.closing {
                return true;
            }
        }
        self.sync_timer();
        self.redraw();
        false
    }

    fn paint(&mut self, hdc: HDC) {
        let (pw, ph) = ((self.w * self.scale).round().max(1.0) as i32, (self.ht * self.scale).round().max(1.0) as i32);
        if (self.fonts.scale - self.scale).abs() > 0.001 {
            self.fonts = Fonts::new(self.scale);
        }
        let Some(cv) = Canvas::lend(pw, ph, self.scale) else { return };
        cv.set_mica(true);
        cv.backdrop(self.dark);
        let mut hits = Vec::new();
        crate::chrome::draw_titlebar(
            &cv,
            self.h,
            self.w,
            self.scale,
            self.dark,
            self.accent(),
            Some("\u{E720}"),
            "Sound Recorder",
            self.cap_hot,
        );
        self.draw_list(&cv, &mut hits);
        self.draw_foot(&cv, &mut hits);
        if self.recording() {
            self.draw_recording(&cv, &mut hits);
        } else {
            self.draw_player(&cv, &mut hits);
        }
        self.hits = hits;
        let at = if self.total() > 0.0 { self.position() / self.total() * 100.0 } else { 0.0 };
        cv.blit_told(hdc, &self.hits, |h| Some(if *h == Hit::Wave { Role::Slider(at.round(), 0.0, 100.0) } else { Role::Button }));
        cv.keep();
    }

    fn ink(&self) -> (Color, Color) {
        if self.dark {
            (rgba(245, 246, 249, 1.0), rgba(168, 173, 184, 1.0))
        } else {
            (rgba(24, 26, 32, 1.0), rgba(92, 98, 110, 1.0))
        }
    }

    fn soft(&self, a: f32) -> Color {
        if self.dark { rgba(255, 255, 255, a) } else { rgba(0, 0, 0, a * 0.7) }
    }

    fn accent(&self) -> Color {
        let (r, g, b) = crate::app_frame::adaptive_accent(self.dark);
        rgba(r, g, b, 1.0)
    }

    fn on_accent(&self, acc: Color) -> Color {
        if acc.r * 0.299 + acc.g * 0.587 + acc.b * 0.114 > 0.58 {
            rgba(16, 16, 22, 1.0)
        } else {
            rgba(255, 255, 255, 1.0)
        }
    }

    /// Round button with a symbol.
    fn round(&self, c: &Canvas, hits: &mut Vec<(Rect, Hit)>, cx: f32, cy: f32, r: f32, icon: &str, hit: Hit, on: bool) {
        let (text, faint) = self.ink();
        let hot = on && self.hover == Some(hit);
        c.circle(cx, cy, r, self.soft(if hot { 0.17 } else { 0.08 }));
        c.stroke(rc(cx - r, cy - r, cx + r, cy + r), r, self.soft(if hot { 0.26 } else { 0.12 }), 1.0);
        let f = if r > 22.0 { &self.fonts.icon_big } else { &self.fonts.icon };
        let half = if r > 22.0 { 14.0 } else { 11.0 };
        c.text(icon, f, rc(cx - r, cy - half, cx + r, cy + half), if on { text } else { faint });
        if on {
            hits.push((rc(cx - r, cy - r, cx + r, cy + r), hit));
        }
    }

    fn draw_list(&self, c: &Canvas, hits: &mut Vec<(Rect, Hit)>) {
        let (text, sub) = self.ink();
        let acc = self.accent();
        c.text("Recordings", &self.fonts.title, rc(18.0, 44.0, LIST_W - 12.0, 74.0), text);
        let (top, bot) = (82.0, 82.0 + self.view_h());
        c.set_clip(Some(rc(0.0, top, LIST_W, bot)));
        for (i, it) in self.items.iter().enumerate() {
            let y = top + i as f32 * ROW_H - c.glide(1, self.scroll);
            if y + ROW_H < top || y > bot {
                continue;
            }
            let r = rc(10.0, y + 2.0, LIST_W - 8.0, y + ROW_H - 2.0);
            let chosen = self.sel == Some(i) && !self.recording();
            let hot = self.hover == Some(Hit::Row(i));
            if chosen {
                c.fill(r, 8.0, Color { a: if self.dark { if hot { 0.20 } else { 0.15 } } else if hot { 0.15 } else { 0.10 }, ..acc });
                c.stroke(r, 8.0, Color { a: if hot { 0.48 } else { 0.32 }, ..acc }, 1.0);
                c.fill(rc(r.left + 2.5, y + 16.0, r.left + 6.0, y + ROW_H - 16.0), 1.75, acc);
            } else if hot {
                c.fill(r, 8.0, self.soft(0.09));
                c.stroke(r, 8.0, self.soft(0.12), 1.0);
            }
            c.text(keep(&it.name), &self.fonts.body, rc(r.left + 14.0, y + 9.0, r.right - 10.0, y + 29.0), text);
            c.text(keep(&aether_core::local_time::short(it.when)), &self.fonts.small, rc(r.left + 14.0, y + 30.0, r.right - 68.0, y + 48.0), sub);
            if let Some(s) = it.seconds {
                let t = time_text(s);
                let w = c.text_w(&t, &self.fonts.mono_sm);
                c.text(keep(&t), &self.fonts.mono_sm, rc(r.right - 10.0 - w, y + 30.0, r.right - 8.0, y + 48.0), if chosen { text } else { sub });
            }
            hits.push((rc(r.left, r.top.max(top), r.right, r.bottom.min(bot)), Hit::Row(i)));
        }
        c.set_clip(None);
        c.fill(rc(LIST_W, crate::chrome::TITLE_H, LIST_W + 1.0, self.ht), 0.0, self.soft(0.10));
    }

    fn draw_foot(&self, c: &Canvas, hits: &mut Vec<(Rect, Hit)>) {
        let (text, sub) = self.ink();
        let acc = self.accent();
        let y = self.ht - FOOT_H;
        c.fill(rc(0.0, y, LIST_W, y + 1.0), 0.0, self.soft(0.10));
        // Source & microphone selector pill
        let on = !self.recording();
        let r = rc(12.0, y + 10.0, LIST_W - 12.0, y + 44.0);
        let mic_hot = on && self.hover == Some(Hit::Mic);
        c.fill(r, 8.0, self.soft(if mic_hot { 0.14 } else { 0.065 }));
        c.stroke(r, 8.0, self.soft(if mic_hot { 0.24 } else { 0.12 }), 1.0);
        c.text("\u{E720}", &self.fonts.icon, rc(r.left + 4.0, y + 16.0, r.left + 30.0, y + 38.0), if mic_hot { acc } else { sub });
        // What is recorded (pill badge), then with which microphone.
        let short = MODES[self.mode].1;
        let sw = (c.text_w(short, &self.fonts.pill) + 14.0).min(116.0);
        let badge_r = rc(r.left + 32.0, y + 16.0, r.left + 32.0 + sw, y + 38.0);
        c.fill(badge_r, 6.0, Color { a: if self.dark { 0.20 } else { 0.13 }, ..acc });
        c.stroke(badge_r, 6.0, Color { a: 0.36, ..acc }, 1.0);
        c.text(short, &self.fonts.pill, badge_r, if on { text } else { sub });
        if self.mode != 3 {
            let name = self.mic_name();
            let name = name.as_deref().map(keep).unwrap_or("Default microphone");
            c.text(name, &self.fonts.small, rc(badge_r.right + 8.0, y + 18.0, r.right - 26.0, y + 38.0), if mic_hot { text } else { sub });
        }
        c.text("\u{E70D}", &self.fonts.icon, rc(r.right - 26.0, y + 16.0, r.right - 4.0, y + 38.0), if mic_hot { text } else { sub });
        if on {
            hits.push((r, Hit::Mic));
        }
        // High-contrast Record / Stop primary action button
        let (cx, cy) = (LIST_W / 2.0, y + 88.0);
        let hot = !self.saving && matches!(self.hover, Some(Hit::Record | Hit::StopRecording));
        let red = if hot { rgba(236, 62, 54, 1.0) } else { rgba(216, 46, 40, 1.0) };
        let halo_a = if self.recording() { if hot { 0.26 } else { 0.18 } } else if hot { 0.20 } else { 0.10 };
        c.circle(cx, cy, 31.0, rgba(226, 52, 46, halo_a));
        c.stroke(rc(cx - 31.0, cy - 31.0, cx + 31.0, cy + 31.0), 31.0, rgba(236, 62, 54, if hot || self.recording() { 0.78 } else { 0.42 }), 1.5);
        c.circle(cx, cy, 24.5, if self.saving { self.soft(0.22) } else { red });
        c.stroke(rc(cx - 24.5, cy - 24.5, cx + 24.5, cy + 24.5), 24.5, rgba(255, 255, 255, if hot { 0.34 } else { 0.20 }), 1.0);
        let hit = if self.recording() { Hit::StopRecording } else { Hit::Record };
        if self.recording() {
            c.fill(rc(cx - 8.5, cy - 8.5, cx + 8.5, cy + 8.5), 2.5, rgba(255, 255, 255, 1.0));
        } else {
            c.text("\u{E720}", &self.fonts.icon_big, rc(cx - 24.0, cy - 14.0, cx + 24.0, cy + 14.0), rgba(255, 255, 255, 1.0));
        }
        if !self.saving {
            hits.push((rc(cx - 31.0, cy - 31.0, cx + 31.0, cy + 31.0), hit));
        }
    }

    fn mic_name(&self) -> Option<String> {
        let id = self.mic.as_ref()?;
        MICS.with(|m| m.borrow().iter().find(|m| m.id == *id).map(|m| m.name.clone()))
    }

    /// Bars around a middle line; `done` = share drawn in the accent color.
    fn draw_bars(&self, c: &Canvas, r: Rect, bars: &[f32], done: f32, col: Color) {
        let mid = (r.top + r.bottom) / 2.0;
        let step = (r.right - r.left) / bars.len().max(1) as f32;
        for (i, b) in bars.iter().enumerate() {
            let x = r.left + i as f32 * step;
            // Quiet speech is small in numbers; the square root makes it visible.
            let half = (b.sqrt() * (r.bottom - r.top) / 2.0).max(1.0);
            let k = if (i as f32 + 0.5) / bars.len() as f32 <= done { col } else { self.soft(0.28) };
            c.fill(rc(x, mid - half, x + (step - 2.0).max(1.0), mid + half), 1.0, k);
        }
    }

    fn draw_recording(&self, c: &Canvas, hits: &mut Vec<(Rect, Hit)>) {
        let Some(rec) = &self.rec else { return };
        let (text, sub) = self.ink();
        let acc = self.accent();
        let (l, r) = (LIST_W + 32.0, self.w - 32.0);
        let cx = (l + r) / 2.0;
        let (state, dot_col, border_col) = if self.saving {
            ("Saving\u{2026}", acc, Color { a: 0.45, ..acc })
        } else if !rec.running() {
            ("Starting the microphone\u{2026}", acc, Color { a: 0.45, ..acc })
        } else if rec.paused() {
            ("Paused", rgba(242, 180, 62, 1.0), rgba(242, 180, 62, 0.45))
        } else {
            ("Recording", rgba(232, 58, 52, 1.0), rgba(232, 58, 52, 0.52))
        };
        let red = rgba(232, 62, 56, 1.0);
        let live = rec.running() && !rec.paused() && !self.saving;
        let pill_w = (c.text_w(state, &self.fonts.pill) + 34.0).min((r - l).max(96.0));
        let pill = rc(cx - pill_w * 0.5, 48.0, cx + pill_w * 0.5, 74.0);
        c.fill(pill, 13.0, self.soft(0.08));
        c.stroke(pill, 13.0, border_col, 1.0);
        c.circle(pill.left + 13.0, (pill.top + pill.bottom) * 0.5, 4.0, dot_col);
        c.text(state, &self.fonts.pill, rc(pill.left + 20.0, pill.top, pill.right - 8.0, pill.bottom), if live { red } else { text });

        c.text(keep(&time_text(rec.seconds())), &self.fonts.clock, rc(l, 80.0, r, 136.0), text);
        let mid = self.ht * 0.46;
        let half = (self.ht * 0.16).clamp(40.0, 124.0);
        let wave_card = rc(l, mid - half + 20.0, r, mid + half + 36.0);
        crate::chrome::draw_card(
            c,
            wave_card,
            12.0,
            self.dark,
            if self.dark { rgba(255, 255, 255, 0.04) } else { rgba(255, 255, 255, 0.72) },
            self.soft(0.10),
        );
        let inner = rc(wave_card.left + 14.0, wave_card.top + 12.0, wave_card.right - 14.0, wave_card.bottom - 12.0);
        let n = (((inner.right - inner.left) / 5.0) as usize).max(10);
        let mut bars = rec.tail(n);
        let empty = n - bars.len();
        bars.splice(0..0, std::iter::repeat_n(0.0, empty));
        self.draw_bars(c, inner, &bars, 1.0, if live { red } else { sub });

        let y = self.ht - 64.0;
        let on = rec.running() && !self.saving;
        self.round(c, hits, cx - 88.0, y, 22.0, "\u{E7C1}", Hit::AddMarker, on);
        if !self.rec_markers.is_empty() {
            let ml = format!("{} marker{}", self.rec_markers.len(), if self.rec_markers.len() == 1 { "" } else { "s" });
            c.text(keep(&ml), &self.fonts.pill, rc(l, y + 28.0, r, y + 48.0), rgba(242, 180, 62, 1.0));
        }
        self.round(c, hits, cx - 32.0, y, 25.0, if rec.paused() { "\u{E768}" } else { "\u{E769}" }, Hit::PauseRecording, on);
        // Primary Stop button with high-contrast crimson surface
        let stop_hot = !self.saving && self.hover == Some(Hit::StopRecording);
        let stop_bg = if self.saving { self.soft(0.20) } else if stop_hot { rgba(238, 66, 58, 1.0) } else { rgba(216, 46, 40, 1.0) };
        c.circle(cx + 38.0, y, 25.0, stop_bg);
        c.stroke(rc(cx + 13.0, y - 25.0, cx + 63.0, y + 25.0), 25.0, rgba(255, 255, 255, if stop_hot { 0.34 } else { 0.20 }), 1.0);
        c.fill(rc(cx + 38.0 - 7.5, y - 7.5, cx + 38.0 + 7.5, y + 7.5), 2.0, rgba(255, 255, 255, 1.0));
        if !self.saving {
            hits.push((rc(cx + 13.0, y - 25.0, cx + 63.0, y + 25.0), Hit::StopRecording));
        }
    }

    fn draw_player(&self, c: &Canvas, hits: &mut Vec<(Rect, Hit)>) {
        let (text, sub) = self.ink();
        let acc = self.accent();
        let (l, r) = (LIST_W + 32.0, self.w - 32.0);
        let mut top = 46.0;
        if let Some((note, settings)) = &self.note {
            let b = rc(l, top, r, top + 40.0);
            c.fill(b, 8.0, rgba(216, 59, 52, if self.dark { 0.22 } else { 0.12 }));
            c.stroke(b, 8.0, rgba(216, 59, 52, 0.40), 1.0);
            let end = if *settings { r - 130.0 } else { r - 12.0 };
            c.text(note, &self.fonts.small, rc(l + 14.0, top + 11.0, end, top + 32.0), text);
            if *settings {
                let k = rc(r - 122.0, top + 6.0, r - 8.0, top + 34.0);
                let s_hot = self.hover == Some(Hit::MicSettings);
                c.fill(k, 6.0, self.soft(if s_hot { 0.20 } else { 0.11 }));
                c.stroke(k, 6.0, self.soft(if s_hot { 0.28 } else { 0.16 }), 1.0);
                c.text("Open settings", &self.fonts.center, rc(k.left, k.top + 5.0, k.right, k.bottom), text);
                hits.push((k, Hit::MicSettings));
            }
            top += 50.0;
        }
        let Some(it) = self.item() else {
            let cx = (l + r) * 0.5;
            let cy = self.ht * 0.44;
            let card = rc((cx - 170.0).max(l), cy - 72.0, (cx + 170.0).min(r), cy + 72.0);
            crate::chrome::draw_card(
                c,
                card,
                14.0,
                self.dark,
                if self.dark { rgba(255, 255, 255, 0.045) } else { rgba(255, 255, 255, 0.78) },
                self.soft(0.11),
            );
            c.circle(cx, cy - 26.0, 24.0, Color { a: if self.dark { 0.18 } else { 0.12 }, ..acc });
            c.text("\u{E720}", &self.fonts.icon_big, rc(cx - 24.0, cy - 40.0, cx + 24.0, cy - 12.0), acc);
            c.text("No recordings yet", &self.fonts.center, rc(card.left + 14.0, cy + 8.0, card.right - 14.0, cy + 30.0), text);
            c.text("Press the red button or Ctrl+R to start.", &self.fonts.center, rc(card.left + 14.0, cy + 32.0, card.right - 14.0, cy + 54.0), sub);
            return;
        };
        // Heading and file buttons
        let mut x = r - 16.0;
        for (icon, hit) in [("\u{E74D}", Hit::Delete), ("\u{E8AC}", Hit::Rename), ("\u{E838}", Hit::Folder)] {
            self.round(c, hits, x, top + 20.0, 17.0, icon, hit, true);
            x -= 42.0;
        }
        c.text(keep(&it.name), &self.fonts.title, rc(l, top, x + 10.0, top + 30.0), text);
        c.text(keep(&aether_core::local_time::short(it.when)), &self.fonts.small, rc(l, top + 32.0, x + 10.0, top + 50.0), sub);
        // Picture of the sound inside an Obsidian card; a click seeks there.
        let (total, pos) = (self.total(), self.position());
        let card_r = rc(l, top + 64.0, r, (self.ht - 182.0).max(top + 120.0));
        crate::chrome::draw_card(
            c,
            card_r,
            12.0,
            self.dark,
            if self.dark { rgba(255, 255, 255, 0.04) } else { rgba(255, 255, 255, 0.72) },
            self.soft(0.10),
        );
        let area = rc(card_r.left + 14.0, card_r.top + 14.0, card_r.right - 14.0, card_r.bottom - 14.0);
        let n = (((area.right - area.left) / 5.0) as usize).max(10);
        match &self.wave {
            Some(w) => {
                let done = if total > 0.0 { (pos / total) as f32 } else { 0.0 };
                let aw = (area.right - area.left).max(1.0);
                // Highlight selected trim span on waveform
                if let Some((ta, tb)) = self.trim_range() {
                    let x0 = area.left + aw * (ta / total.max(0.001)) as f32;
                    let x1 = area.left + aw * (tb / total.max(0.001)) as f32;
                    c.fill(rc(area.left, area.top, x0, area.bottom), 0.0, rgba(0, 0, 0, 0.32));
                    c.fill(rc(x1, area.top, area.right, area.bottom), 0.0, rgba(0, 0, 0, 0.32));
                    c.fill(rc(x0, area.top, x1, area.bottom), 4.0, Color { a: 0.14, ..acc });
                    c.fill(rc(x0 - 1.5, area.top, x0 + 1.5, area.bottom), 1.0, acc);
                    c.fill(rc(x1 - 1.5, area.top, x1 + 1.5, area.bottom), 1.0, acc);
                }
                self.draw_bars(c, area, &fit(&w.bars, n), done, acc);
                // Render timestamp markers as clickable amber pins on the waveform
                let amber = rgba(245, 158, 11, 1.0);
                for (mi, &mt) in self.markers.iter().enumerate() {
                    let mx = area.left + aw * (mt / total.max(0.001)).clamp(0.0, 1.0) as f32;
                    c.fill(rc(mx - 1.0, area.top, mx + 1.0, area.bottom), 1.0, amber);
                    c.circle(mx, area.top + 5.0, 4.5, amber);
                    hits.push((rc(mx - 7.0, area.top - 2.0, mx + 7.0, area.top + 16.0), Hit::MarkerJump(mi)));
                }
                let px = area.left + aw * done.clamp(0.0, 1.0);
                c.fill(rc(px - 1.0, area.top, px + 1.0, area.bottom), 1.0, text);
                hits.push((area, Hit::Wave));
            }
            None => {
                let y = (area.top + area.bottom) / 2.0;
                let t = if self.wave_bad { "This recording can't be read." } else { "Reading the recording\u{2026}" };
                c.text(t, &self.fonts.center, rc(area.left, y - 10.0, area.right, y + 12.0), sub);
            }
        }
        // Aligned tabular timer footer
        let y = self.ht - 168.0;
        let pos_s = time_text(pos);
        c.text(keep(&pos_s), &self.fonts.mono_sm, rc(l + 2.0, y, l + 100.0, y + 18.0), text);
        if let Some((ta, tb)) = self.trim_range() {
            let tr_lbl = format!("Trim: {} – {}", time_text(ta), time_text(tb));
            c.text(keep(&tr_lbl), &self.fonts.pill, rc(l + 96.0, y, r - 96.0, y + 18.0), acc);
        } else if !self.markers.is_empty() {
            let ml = format!("{} marker{}  ·  M add", self.markers.len(), if self.markers.len() == 1 { "" } else { "s" });
            c.text(keep(&ml), &self.fonts.pill, rc(l + 96.0, y, r - 96.0, y + 18.0), rgba(245, 158, 11, 1.0));
        }
        let tot_s = time_text(total);
        let tot_w = c.text_w(&tot_s, &self.fonts.mono_sm);
        c.text(keep(&tot_s), &self.fonts.mono_sm, rc(r - tot_w - 2.0, y, r + 2.0, y + 18.0), sub);

        // Studio Action Strip: Marker (M) | In [ | Out ] | Save Trim | Normalize | Export WAV/M4A
        let sy = self.ht - 138.0;
        let sh = 28.0;
        let is_wav = it.path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("wav"));
        let exp_lbl = if is_wav { "Export M4A" } else { "Export WAV" };
        let has_trim = self.trim_range().is_some();
        let mut pills: Vec<(&str, Hit, bool)> = vec![
            ("Flag (M)", Hit::AddMarker, false),
            ("In [", Hit::TrimIn, self.trim_in.is_some()),
            ("Out ]", Hit::TrimOut, self.trim_out.is_some()),
        ];
        if has_trim {
            pills.push(("Save Trim", Hit::SaveTrim, true));
            pills.push(("Clear", Hit::TrimClear, false));
        }
        pills.push(("Normalize", Hit::Normalize, false));
        pills.push((exp_lbl, Hit::ExportAlt, false));
        let mut px = l;
        for (lbl, hit, primary) in pills {
            let pw = (c.text_w(lbl, &self.fonts.pill) + 18.0).max(50.0);
            if px + pw > r + 2.0 {
                break;
            }
            let pr = rc(px, sy, px + pw, sy + sh);
            let hot = !self.wave_bad && self.hover == Some(hit);
            let bg = if primary {
                Color { a: if hot { 0.95 } else { 0.84 }, ..acc }
            } else {
                self.soft(if hot { 0.16 } else { 0.075 })
            };
            let bd = if primary { acc } else { self.soft(if hot { 0.28 } else { 0.13 }) };
            let fg = if primary { self.on_accent(acc) } else { text };
            c.fill(pr, 7.0, bg);
            c.stroke(pr, 7.0, bd, 1.0);
            c.text(lbl, &self.fonts.pill, pr, fg);
            if !self.wave_bad {
                hits.push((pr, hit));
            }
            px += pw + 6.0;
        }

        let (cx, cy, ok) = ((l + r) / 2.0, self.ht - 64.0, !self.wave_bad);
        self.round(c, hits, cx - 64.0, cy, 20.0, "\u{ED3C}", Hit::Back, ok);
        // Primary Play / Pause button in accent with luminance-safe ink
        let play_hot = ok && self.hover == Some(Hit::Play);
        let play_bg = if !ok {
            self.soft(0.10)
        } else if play_hot {
            if self.dark {
                Color {
                    r: (acc.r + (1.0 - acc.r) * 0.14).clamp(0.0, 1.0),
                    g: (acc.g + (1.0 - acc.g) * 0.14).clamp(0.0, 1.0),
                    b: (acc.b + (1.0 - acc.b) * 0.14).clamp(0.0, 1.0),
                    a: 1.0,
                }
            } else {
                Color { r: acc.r * 0.88, g: acc.g * 0.88, b: acc.b * 0.88, a: 1.0 }
            }
        } else {
            acc
        };
        let play_ink = if ok { self.on_accent(acc) } else { sub };
        c.circle(cx, cy, 27.0, play_bg);
        c.stroke(rc(cx - 27.0, cy - 27.0, cx + 27.0, cy + 27.0), 27.0, Color { a: if play_hot { 0.34 } else { 0.18 }, ..play_ink }, 1.0);
        c.text(if self.playing() { "\u{E769}" } else { "\u{E768}" }, &self.fonts.icon_big, rc(cx - 27.0, cy - 14.0, cx + 27.0, cy + 14.0), play_ink);
        if ok {
            hits.push((rc(cx - 27.0, cy - 27.0, cx + 27.0, cy + 27.0), Hit::Play));
        }
        self.round(c, hits, cx + 64.0, cy, 20.0, "\u{ED3D}", Hit::Forward, ok);
        let k = rc(cx + 104.0, cy - 15.0, cx + 162.0, cy + 15.0);
        let sp_hot = self.hover == Some(Hit::Speed);
        c.fill(k, 15.0, self.soft(if sp_hot { 0.17 } else { 0.08 }));
        c.stroke(k, 15.0, self.soft(if sp_hot { 0.26 } else { 0.12 }), 1.0);
        c.text(keep(&speed_text(SPEEDS[self.speed])), &self.fonts.pill, k, text);
        hits.push((k, Hit::Speed));
    }
}

pub fn speed_text(s: f64) -> String {
    format!("{s}\u{D7}")
}

thread_local! {
    /// Microphones as of the last look, for the name below the list.
    static MICS: RefCell<Vec<audio::Mic>> = const { RefCell::new(Vec::new()) };
}

/// Menu below `r`; returns the chosen entry. Runs without holding the window's state.
fn menu(h: HWND, r: Rect, entries: &[(String, bool, bool)]) -> Option<usize> {
    let sc = with(|a| a.scale)?;
    let mut pt = POINT { x: (r.left * sc) as i32, y: (r.top * sc) as i32 };
    // SAFETY: menu made and destroyed here; the strings live for the calls.
    unsafe {
        let _ = ClientToScreen(h, &mut pt);
        let m = CreatePopupMenu().ok()?;
        for (i, (t, checked, own)) in entries.iter().enumerate() {
            if t == "-" {
                let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
                continue;
            }
            let _raw = own.then(crate::lang::raw);
            let f = MF_STRING | if *checked { MF_CHECKED } else { MF_UNCHECKED };
            let _ = crate::lang::AppendMenuW(m, f, i + 1, &HSTRING::from(t.as_str()));
        }
        let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_LEFTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, Some(0), h, None).0 as usize;
        let _ = DestroyMenu(m);
        id.checked_sub(1)
    }
}

fn hit_rect(hit: Hit) -> Rect {
    with(|a| a.hits.iter().find(|(_, x)| *x == hit).map(|(r, _)| *r)).flatten().unwrap_or(rc(0.0, 0.0, 0.0, 0.0))
}

fn act(h: HWND, hit: Hit) {
    match hit {
        Hit::Row(i) => {
            with(|a| a.select(i));
        }
        Hit::Record => {
            with(|a| a.start_recording());
        }
        Hit::StopRecording => {
            with(|a| a.stop_recording());
        }
        Hit::PauseRecording => {
            with(|a| a.pause_recording());
        }
        Hit::Play => {
            with(|a| a.play_pause());
        }
        Hit::Back => {
            with(|a| a.seek(a.position() - 10.0));
        }
        Hit::Forward => {
            with(|a| a.seek(a.position() + 30.0));
        }
        Hit::Wave => {}
        Hit::Speed => {
            let cur = with(|a| a.speed).unwrap_or(1);
            let list: Vec<_> = SPEEDS.iter().enumerate().map(|(i, s)| (speed_text(*s), i == cur, true)).collect();
            if let Some(i) = menu(h, hit_rect(hit), &list) {
                with(|a| {
                    a.speed = i;
                    if let Some(p) = &a.player {
                        p.speed(SPEEDS[i]);
                    }
                    a.redraw();
                });
            }
        }
        Hit::Mic => {
            let list = audio::microphones();
            MICS.with(|m| *m.borrow_mut() = list.clone());
            let cur = with(|a| a.mic.clone()).flatten();
            let mode = with(|a| a.mode).unwrap_or(0);
            let mut e: Vec<_> = MODES.iter().enumerate().map(|(i, m)| (m.0.to_string(), i == mode, false)).collect();
            e.push(("-".into(), false, false));
            e.push(("Default microphone".to_string(), cur.is_none(), false));
            e.extend(list.iter().map(|m| (m.name.clone(), cur.as_deref() == Some(m.id.as_str()), true)));
            let picked = menu(h, hit_rect(hit), &e);
            if let Some(i) = picked.filter(|i| *i < MODES.len()) {
                crate::reg::set_our_dword(REG_MODE, i as u32);
                with(|a| {
                    a.mode = i;
                    a.redraw();
                });
            } else if let Some(i) = picked.and_then(|i| i.checked_sub(MODES.len() + 1)) {
                let id = i.checked_sub(1).and_then(|i| list.get(i)).map(|m| m.id.clone());
                match &id {
                    Some(id) => crate::reg::set_string(crate::reg::OUR_KEY, REG_MIC, id),
                    None => crate::reg::delete_value(crate::reg::OUR_KEY, REG_MIC),
                };
                with(|a| {
                    a.mic = id;
                    a.redraw();
                });
            }
        }
        Hit::MicSettings => {
            let uri = "ms-settings:privacy-microphone";
            if !aether_shell_core::links::shell_ipc::ask_shell_open(uri) {
                open(uri);
            }
        }
        Hit::Folder => {
            if let Some(dir) = with(|a| a.spare.as_ref().filter(|_| a.in_spare).unwrap_or(&a.dir).to_string_lossy().into_owned()) {
                if !aether_shell_core::links::shell_ipc::ask_shell_open(&dir) {
                    open(&dir);
                }
            }
        }
        Hit::Rename => rename(h),
        Hit::Delete => delete(h),
        Hit::AddMarker => {
            with(|a| a.add_marker());
        }
        Hit::MarkerJump(mi) => {
            with(|a| {
                if let Some(&t) = a.markers.get(mi) {
                    a.seek(t);
                }
            });
        }
        Hit::TrimIn => {
            with(|a| {
                a.trim_in = Some(a.position());
                a.redraw();
            });
        }
        Hit::TrimOut => {
            with(|a| {
                a.trim_out = Some(a.position());
                a.redraw();
            });
        }
        Hit::TrimClear => {
            with(|a| {
                a.trim_in = None;
                a.trim_out = None;
                a.redraw();
            });
        }
        Hit::SaveTrim => {
            let req = with(|a| Some((a.item()?.path.clone(), a.trim_range()?))).flatten();
            if let Some((src, (ta, tb))) = req {
                let out = files::derived_name(&src, "Trimmed", "m4a");
                match audio::process_recording(&src, Some((ta, tb)), false, false, &out) {
                    Ok((secs, _)) => {
                        with(|a| {
                            a.trim_in = None;
                            a.trim_out = None;
                            a.note = Some((format!("Saved trimmed M4A ({})", time_text(secs)), false));
                            a.refresh(Some(out));
                            a.redraw();
                        });
                    }
                    Err(e) => {
                        with(|a| {
                            a.note = Some((e, false));
                            a.redraw();
                        });
                    }
                }
            }
        }
        Hit::Normalize => {
            let req = with(|a| Some((a.item()?.path.clone(), a.trim_range()))).flatten();
            if let Some((src, trim)) = req {
                let out = files::derived_name(&src, "Normalized", "m4a");
                match audio::process_recording(&src, trim, true, false, &out) {
                    Ok((_, db)) => {
                        with(|a| {
                            a.note = Some((format!("Auto-normalized to -1 dB ({db:+.1} dB) -> M4A"), false));
                            a.refresh(Some(out));
                            a.redraw();
                        });
                    }
                    Err(e) => {
                        with(|a| {
                            a.note = Some((e, false));
                            a.redraw();
                        });
                    }
                }
            }
        }
        Hit::ExportAlt => {
            let req = with(|a| Some((a.item()?.path.clone(), a.trim_range()))).flatten();
            if let Some((src, trim)) = req {
                let is_wav = src.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("wav"));
                let (ext, as_wav) = if is_wav { ("m4a", false) } else { ("wav", true) };
                let out = files::derived_name(&src, "", ext);
                match audio::process_recording(&src, trim, false, as_wav, &out) {
                    Ok((secs, _)) => {
                        with(|a| {
                            a.note = Some((format!("Exported {} ({})", ext.to_ascii_uppercase(), time_text(secs)), false));
                            a.refresh(Some(out));
                            a.redraw();
                        });
                    }
                    Err(e) => {
                        with(|a| {
                            a.note = Some((e, false));
                            a.redraw();
                        });
                    }
                }
            }
        }
    }
}

fn open(what: &str) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    // SAFETY: NUL-terminated strings that live for the call.
    unsafe {
        let _ = ShellExecuteW(None, PCWSTR::null(), &HSTRING::from(what), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

fn chosen() -> Option<Item> {
    with(|a| if a.recording() { None } else { a.item().cloned() }).flatten()
}

fn say(h: HWND, text: &str) {
    let (t, c) = (to_wide_z(text), to_wide_z("Sound Recorder"));
    // SAFETY: strings live for the call.
    unsafe {
        crate::lang::MessageBoxW(Some(h), pcw(&t), pcw(&c), MB_OK | MB_ICONINFORMATION);
    }
}

fn rename(h: HWND) {
    let Some(it) = chosen() else { return };
    let Some(name) = crate::app_frame::prompt_text(h, "Rename", "Name", &it.name) else { return };
    let r = with(|a| {
        if let Some(p) = &a.player {
            p.close();
        }
        a.loaded = None;
        let r = files::rename(&it.path, &name);
        a.refresh(Some(r.clone().unwrap_or_else(|_| it.path.clone())));
        a.redraw();
        r
    });
    if let Some(Err(e)) = r {
        say(h, e);
    }
}

fn delete(h: HWND) {
    let Some(it) = chosen() else { return };
    let next = with(|a| {
        if let Some(p) = &a.player {
            p.close();
        }
        a.loaded = None;
        let i = a.sel.unwrap_or(0);
        a.items.get(i + 1).or_else(|| i.checked_sub(1).and_then(|i| a.items.get(i))).map(|i| i.path.clone())
    })
    .flatten();
    let gone = matches!(aether_shell_core::files::file_ops::recycle_paths(h, &[it.path.to_string_lossy().into_owned()], true), Ok(true));
    with(|a| {
        a.refresh(if gone { next } else { Some(it.path.clone()) });
        a.redraw();
    });
}

fn key(h: HWND, vk: u16) -> bool {
    // SAFETY: only reads the keyboard state.
    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
    let rec = with(|a| a.recording()).unwrap_or(false);
    let step = |by: f64| with(|a| a.seek(a.position() + by));
    let pick = |by: isize| {
        with(|a| {
            let i = a.sel.map_or(0, |i| i.saturating_add_signed(by));
            a.select(i.min(a.items.len().saturating_sub(1)));
        })
    };
    match VIRTUAL_KEY(vk) {
        VK_R if ctrl => act(h, if rec { Hit::StopRecording } else { Hit::Record }),
        VK_M => act(h, Hit::AddMarker),
        VK_I if !rec => act(h, Hit::TrimIn),
        VK_O if !rec => act(h, Hit::TrimOut),
        VK_OEM_4 if !rec => drop(with(|a| a.jump_marker(-1))),
        VK_OEM_6 if !rec => drop(with(|a| a.jump_marker(1))),
        VK_SPACE => act(h, if rec { Hit::PauseRecording } else { Hit::Play }),
        VK_ESCAPE if rec => act(h, Hit::StopRecording),
        VK_LEFT if !rec => drop(step(-5.0)),
        VK_RIGHT if !rec => drop(step(5.0)),
        VK_UP => drop(pick(-1)),
        VK_DOWN => drop(pick(1)),
        VK_F2 => rename(h),
        VK_DELETE => delete(h),
        VK_F5 => drop(with(|a| {
            a.refresh(None);
            a.redraw();
        })),
        _ => return false,
    }
    true
}

unsafe extern "system" fn wnd_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_GETMINMAXINFO {
        crate::app_frame::keep_min_size(h, lp, 700.0, 460.0);
        return LRESULT(0);
    }
    if APP.with(|a| a.try_borrow().is_err()) {
        return crate::app_frame::busy_message(h, m, wp, lp);
    }
    let at = |lp: LPARAM| {
        let sc = with(|a| a.scale).unwrap_or(1.0);
        ((lp.0 & 0xFFFF) as i16 as f32 / sc, ((lp.0 >> 16) & 0xFFFF) as i16 as f32 / sc)
    };
    if with(|a| a.msg_settings != 0 && m == a.msg_settings).unwrap_or(false) || m == WM_SETTINGCHANGE {
        with(|a| {
            a.dark = want_dark();
            apply_frame(h, a.dark, true);
            a.redraw();
        });
        return LRESULT(0);
    }
    match m {
        WM_NCCALCSIZE | WM_NCHITTEST | WM_NCMOUSEMOVE | 0x02A2 | WM_NCLBUTTONDOWN => {
            let mut handled = None;
            with(|a| {
                handled = crate::chrome::handle_nc_msg(
                    h,
                    m,
                    wp,
                    lp,
                    a.scale,
                    a.w,
                    a.ht,
                    0.0,
                    a.w - crate::chrome::STRIP_W,
                    &mut a.cap_hot,
                );
            });
            if handled.is_none() && m == WM_NCCALCSIZE {
                handled = Some(crate::chrome::nc_calc_size(h, wp, lp));
            }
            if let Some(res) = handled {
                return res;
            }
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            with(|a| a.paint(dc));
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_SIZE => {
            with(|a| {
                if wp.0 == 1 {
                    Canvas::release_cached_and_trim(); // minimized
                } else {
                    a.w = ((lp.0 & 0xFFFF) as u16 as f32 / a.scale).max(1.0);
                    a.ht = (((lp.0 >> 16) & 0xFFFF) as u16 as f32 / a.scale).max(1.0);
                    a.scroll = a.scroll.min((a.items.len() as f32 * ROW_H - a.view_h()).max(0.0));
                    a.redraw();
                }
            });
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            with(|a| a.scale = (wp.0 & 0xFFFF).max(96) as f32 / 96.0);
            let r = *(lp.0 as *const RECT);
            let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == TICK => {
            if with(|a| a.tick()).unwrap_or(false) {
                let _ = DestroyWindow(h);
            }
            return LRESULT(0);
        }
        WM_NEWS => {
            with(|a| a.news());
            return LRESULT(0);
        }
        WM_ACTIVATE if wp.0 & 0xFFFF != 0 => {
            // Recordings may have been added or removed elsewhere.
            with(|a| {
                if !a.recording() {
                    a.refresh(None);
                    a.redraw();
                }
            });
        }
        WM_MOUSEWHEEL => {
            let d = (wp.0 >> 16) as u16 as i16 as f32 / 120.0;
            with(|a| {
                let max = (a.items.len() as f32 * ROW_H - a.view_h()).max(0.0);
                a.scroll = (a.scroll - d * ROW_H).clamp(0.0, max);
                a.redraw();
            });
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (x, y) = at(lp);
            with(|a| {
                if !a.tracking {
                    let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                    a.tracking = TrackMouseEvent(&mut t).is_ok();
                }
                if a.drag {
                    let (l, r) = (LIST_W + 46.0, a.w - 46.0);
                    a.at = ((x - l) / (r - l).max(1.0)).clamp(0.0, 1.0) as f64 * a.total();
                    a.redraw();
                }
                let cap_changed = crate::chrome::update_client_caption_hover(x, y, a.w, &mut a.cap_hot);
                let hit = a.hits.iter().rev().find(|(r, _)| inside(r, x, y)).map(|(_, h)| *h);
                if hit != a.hover || cap_changed {
                    a.hover = hit;
                    a.redraw();
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with(|a| {
                a.tracking = false;
                a.hover = None;
                a.cap_hot = None;
                a.redraw();
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (x, y) = at(lp);
            let cap_consumed = with(|a| crate::chrome::handle_client_caption_click(h, x, y, a.w)).unwrap_or(false);
            if cap_consumed {
                return LRESULT(0);
            }
            let hit = with(|a| a.hits.iter().rev().find(|(r, _)| inside(r, x, y)).map(|(_, h)| *h)).flatten();
            if hit == Some(Hit::Wave) {
                with(|a| {
                    a.drag = true;
                    let (l, r) = (LIST_W + 46.0, a.w - 46.0);
                    a.at = ((x - l) / (r - l).max(1.0)).clamp(0.0, 1.0) as f64 * a.total();
                    a.redraw();
                });
                SetCapture(h);
            } else if let Some(hit) = hit {
                act(h, hit);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            if with(|a| a.drag).unwrap_or(false) {
                with(|a| {
                    let t = a.at;
                    a.seek(t);
                    a.drag = false;
                });
                let _ = ReleaseCapture();
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            if key(h, wp.0 as u16) {
                return LRESULT(0);
            }
        }
        WM_CLOSE => {
            // A running recording is completed first.
            let wait = with(|a| {
                let rec = a.recording();
                if rec {
                    a.closing = true;
                    a.stop_recording();
                }
                rec
            });
            if wait != Some(true) {
                let _ = DestroyWindow(h);
            }
            return LRESULT(0);
        }
        WM_ENDSESSION if wp.0 != 0 => {
            with(|a| {
                if let Some(r) = &mut a.rec {
                    r.stop_now();
                }
            });
            return LRESULT(0);
        }
        WM_DESTROY => {
            save_window(h, REG_WINDOW, None);
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

pub fn run() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let test = args.iter().any(|a| a == "--no-hw");
    let own = args.iter().find_map(|a| a.strip_prefix("--folder=")).map(PathBuf::from);
    let spare = if own.is_none() { files::spare_folder() } else { None };
    let dir = own.unwrap_or_else(files::folder);
    let class = to_wide_z(CLASS);
    // SAFETY: standard window start-up on the UI thread.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if !test {
            if let Ok(prev) = FindWindowW(pcw(&class), PCWSTR::null()) {
                if IsIconic(prev).as_bool() {
                    let _ = ShowWindow(prev, SW_RESTORE);
                }
                let _ = SetForegroundWindow(prev);
                return 0;
            }
        }
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let (big, small) = crate::app_frame::load_app_icons();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: inst.into(),
            hIcon: big,
            hIconSm: small,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: pcw(&class),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let sc = windows::Win32::UI::HiDpi::GetDpiForSystem().max(96) as f32 / 96.0;
        let title = to_wide_z(&crate::lang::tr("Sound Recorder"));
        let (w, ht) = ((960.0 * sc) as i32, (620.0 * sc) as i32);
        let Ok(h) = CreateWindowExW(WINDOW_EX_STYLE(0), pcw(&class), pcw(&title), WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, w, ht, None, None, Some(inst.into()), None) else {
            return 1;
        };
        let dark = want_dark();
        apply_frame(h, dark, true);
        let _ = DwmExtendFrameIntoClientArea(h, &MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 });
        crate::chrome::apply_borderless_frame(h);
        let scale = GetDpiForWindow(h).max(96) as f32 / 96.0;
        let mut cr = RECT::default();
        let _ = GetClientRect(h, &mut cr);
        let mic = if test { None } else { crate::reg::get_string(crate::reg::OUR_KEY, REG_MIC).filter(|s| !s.is_empty()) };
        if mic.is_some() {
            MICS.with(|m| *m.borrow_mut() = audio::microphones());
        }
        APP.with(|a| {
            *a.borrow_mut() = Some(Box::new(App {
                h,
                dir,
                in_spare: false,
                spare,
                test,
                dark,
                scale,
                w: (cr.right as f32 / scale).max(1.0),
                ht: (cr.bottom as f32 / scale).max(1.0),
                fonts: Fonts::new(scale),
                items: Vec::new(),
                sel: None,
                scroll: 0.0,
                rec: None,
                saving: false,
                closing: false,
                player: None,
                loaded: None,
                at: 0.0,
                speed: 1,
                wave: None,
                wave_bad: false,
                markers: Vec::new(),
                rec_markers: Vec::new(),
                trim_in: None,
                trim_out: None,
                job: Arc::new(AtomicU64::new(0)),
                inbox: Arc::new(Mutex::new(Inbox::default())),
                mic,
                mode: if test { 0 } else { (crate::reg::our_dword(REG_MODE) as usize).min(MODES.len() - 1) },
                note: None,
                hover: None,
                cap_hot: None,
                drag: false,
                tracking: false,
                ticking: false,
                hits: Vec::new(),
                msg_settings: settings_msg(),
            }))
        });
        with(|a| a.refresh(None));
        crate::app_frame::follow_title(h, "Sound Recorder");
        aether_shell_core::guide::on(h, "recorder");
        if !restore_window(h, REG_WINDOW) {
            crate::app_frame::show_first(h);
        }
        let _ = SetForegroundWindow(h);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // The state goes first: it holds the player and the recording.
        let app = APP.with(|a| a.borrow_mut().take());
        drop(app);
        CoUninitialize();
        0
    }
}
