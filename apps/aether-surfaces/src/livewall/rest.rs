//! When the live wallpaper stands still, and how performance / focus-aware modes shape its pipeline.
//! All decision rules are pure so they can be unit-tested without creating desktop windows.

use std::time::Duration;

/// Pipeline performance preference (`[livewall] perf`).
/// Each mode changes real decode, surface resolution, frame-pacing, and memory-trim behavior.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PerfMode {
    /// Minimizes RAM: capped 720p video surface & still, MF low-latency queue, <=24 FPS, fast unload & aggressive trim.
    RamEfficient,
    /// Default balanced pipeline: capped 1080p surface & still, MF low-latency queue, moderate rest hold.
    #[default]
    Balanced,
    /// Full native resolution, standard DXVA hardware queue, smooth 60 FPS, keeps decoder warm for instant resume.
    GpuAccelerated,
}

impl PerfMode {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "ram" | "low" | "ram_efficient" => Self::RamEfficient,
            "gpu" | "high" | "gpu_accelerated" => Self::GpuAccelerated,
            _ => Self::Balanced,
        }
    }

    /// Target swapchain resolution for a monitor of `(w, h)` pixels.
    pub fn surface_size(self, monitor: (u32, u32), is_scene: bool) -> (u32, u32) {
        let (mw, mh) = (monitor.0.max(8), monitor.1.max(8));
        if is_scene {
            let (num, den) = match self {
                Self::RamEfficient => (1u32, 3u32),
                Self::Balanced => (1, 2),
                Self::GpuAccelerated => (3, 4),
            };
            return ((mw * num / den).max(8), (mh * num / den).max(8));
        }
        let max_dim = match self {
            Self::RamEfficient => (1280u32, 720u32),
            Self::Balanced => (1920, 1080),
            Self::GpuAccelerated => return (mw, mh),
        };
        let scale = (f64::from(max_dim.0) / f64::from(mw))
            .min(f64::from(max_dim.1) / f64::from(mh))
            .min(1.0);
        let even = |v: u32| (((f64::from(v) * scale).round() as u32).max(8)).next_multiple_of(2);
        (even(mw), even(mh))
    }

    /// Maximum still-frame width saved to `livewall-still.bmp` (keeps capture & GDI repaint RAM bounded).
    pub fn still_max_width(self) -> u32 {
        match self {
            Self::RamEfficient => 1280,
            Self::Balanced => 1920,
            Self::GpuAccelerated => 2560,
        }
    }

    /// Target resolution used when pre-fitting oversized videos (`fit::prepare`).
    pub fn fit_target(self, monitor: (u32, u32)) -> (u32, u32) {
        self.surface_size(monitor, false)
    }

    /// Effective FPS cap after applying mode limits.
    pub fn effective_fps(self, chosen_fps: u32) -> u32 {
        let c = chosen_fps.clamp(10, 60);
        match self {
            Self::RamEfficient => c.min(24),
            Self::Balanced | Self::GpuAccelerated => c,
        }
    }

    /// Whether to request `MF_LOW_LATENCY` (reduces decode lookahead surface pool).
    pub fn low_latency_decode(self) -> bool {
        !matches!(self, Self::GpuAccelerated)
    }

    /// Whether to apply Windows EcoQoS (`PROCESS_POWER_THROTTLING_EXECUTION_SPEED`).
    pub fn eco_qos(self) -> bool {
        !matches!(self, Self::GpuAccelerated)
    }

    /// DXGI maximum frame latency (`1` saves buffers; `2` allows smoother GPU pipelining).
    pub fn max_frame_latency(self) -> u32 {
        match self {
            Self::GpuAccelerated => 2,
            Self::RamEfficient | Self::Balanced => 1,
        }
    }

    /// How long to hold the paused player warm before releasing the decoder to the guard still process.
    pub fn rest_after(self, action: PauseAction) -> Duration {
        if action == PauseAction::Sleep {
            return Duration::from_secs(2);
        }
        match self {
            Self::RamEfficient => Duration::from_secs(6),
            Self::Balanced => Duration::from_secs(45),
            Self::GpuAccelerated => Duration::from_secs(60),
        }
    }

    /// Periodic DXGI/working-set trim cadence during continuous playback.
    pub fn trim_interval(self) -> Duration {
        match self {
            Self::RamEfficient => Duration::from_secs(60),
            Self::Balanced => Duration::from_secs(180),
            Self::GpuAccelerated => Duration::from_secs(300),
        }
    }
}

/// Focus-aware pause rule (`[livewall] pausemode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PauseMode {
    /// Pause when desktop is fully covered by a window or a fullscreen app is active (default).
    #[default]
    Covered,
    /// Always animate while screen is unlocked and on (resumes even behind windows).
    Always,
    /// Pause whenever any normal application window has foreground focus; resume when desktop is active.
    AppFocused,
    /// Pause when File Explorer (`aetherfiles.exe` or Windows Explorer folder) is focused, or covered/fullscreen.
    ExplorerFocused,
    /// Pause only when a fullscreen app/game/video is active.
    FullscreenOnly,
    /// Pause after user input is idle (60 s), or when covered/fullscreen; resumes immediately on input.
    Idle,
}

impl PauseMode {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "always" => Self::Always,
            "focus" | "app" | "app_focused" => Self::AppFocused,
            "explorer" | "files" | "explorer_focused" => Self::ExplorerFocused,
            "fullscreen" | "fs" => Self::FullscreenOnly,
            "idle" => Self::Idle,
            _ => Self::Covered,
        }
    }
}

/// What to do while paused (`[livewall] pauseaction`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PauseAction {
    /// Freeze cleanly on the last frame while holding the player warm for fast resume (then hand off to guard still).
    #[default]
    Freeze,
    /// Hand off the exact last frame to the guard still immediately and exit the player to reclaim RAM right away.
    Sleep,
}

impl PauseAction {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "sleep" | "unload" | "free" => Self::Sleep,
            _ => Self::Freeze,
        }
    }
}

/// What the PC is doing, as far as it matters here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub locked: bool,
    pub screen_off: bool,
    /// A window fills its whole screen: a game or a film.
    pub full_screen: bool,
    /// On every screen a window covers the desktop.
    pub covered: bool,
    /// A non-desktop application currently holds foreground focus.
    pub app_focused: bool,
    /// File Explorer (`aetherfiles.exe` or Windows Explorer folder) holds foreground focus.
    pub explorer_focused: bool,
    /// No mouse/keyboard input for >= 60 s.
    pub idle: bool,
    pub on_battery: bool,
    /// Windows saves energy.
    pub saver: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Locked,
    ScreenOff,
    FullScreen,
    Covered,
    AppFocused,
    ExplorerFocused,
    Idle,
    Battery,
    Saver,
    /// The user stopped it.
    Paused,
}

/// Why it stands still; `None` = it moves.
/// `battery_too` = the user wants it on battery as well.
/// `mode` = focus-aware pause rule configured by the user.
pub fn rest_with(s: &Seen, battery_too: bool, mode: PauseMode) -> Option<Why> {
    if s.locked {
        return Some(Why::Locked);
    }
    if s.screen_off {
        return Some(Why::ScreenOff);
    }
    if s.saver {
        return Some(Why::Saver);
    }
    if s.on_battery && !battery_too {
        return Some(Why::Battery);
    }
    match mode {
        PauseMode::Always => None,
        PauseMode::FullscreenOnly => s.full_screen.then_some(Why::FullScreen),
        PauseMode::Covered => {
            if s.full_screen {
                Some(Why::FullScreen)
            } else if s.covered {
                Some(Why::Covered)
            } else {
                None
            }
        }
        PauseMode::AppFocused => {
            if s.full_screen {
                Some(Why::FullScreen)
            } else if s.app_focused {
                Some(Why::AppFocused)
            } else if s.covered {
                Some(Why::Covered)
            } else {
                None
            }
        }
        PauseMode::ExplorerFocused => {
            if s.full_screen {
                Some(Why::FullScreen)
            } else if s.explorer_focused {
                Some(Why::ExplorerFocused)
            } else if s.covered {
                Some(Why::Covered)
            } else {
                None
            }
        }
        PauseMode::Idle => {
            if s.full_screen {
                Some(Why::FullScreen)
            } else if s.idle {
                Some(Why::Idle)
            } else if s.covered {
                Some(Why::Covered)
            } else {
                None
            }
        }
    }
}

/// Backwards-compatible default pause check (`PauseMode::Covered`).
pub fn rest(s: &Seen, battery_too: bool) -> Option<Why> {
    rest_with(s, battery_too, PauseMode::Covered)
}

/// (left, top, right, bottom)
pub type Area = (i32, i32, i32, i32);

/// Does `win` hide the desktop on `screen`? A thin edge that stays visible (a rounded corner, the gap of a floating
/// taskbar) is not worth moving for.
pub fn hides(win: Area, screen: Area, most_free: i64) -> bool {
    let (w, h) = ((win.2.min(screen.2) - win.0.max(screen.0)).max(0) as i64, (win.3.min(screen.3) - win.1.max(screen.1)).max(0) as i64);
    let all = (screen.2 - screen.0) as i64 * (screen.3 - screen.1) as i64;
    all > 0 && (all - w * h) * 100 <= all * most_free
}

/// Is every screen hidden by one window?
pub fn all_hidden(windows: &[Area], screens: &[Area]) -> bool {
    !screens.is_empty() && screens.iter().all(|s| windows.iter().any(|w| hides(*w, *s, 12)))
}

/// Action recommended by `PlaybackWatchdog` when a live video stops producing frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchdogAction {
    None,
    /// Soft recovery: re-trigger `Play()` / loop wrap without tearing down GPU or decoder.
    Nudge,
    /// Hard recovery: preserve last frame on guard, recreate decoder/surfaces without restarting AetherRS.
    RecreateDecoder,
    /// Repeated recoveries failed within a short window: fall back cleanly to a built-in scene.
    FallbackScene,
}

/// Pure, deterministic freeze detector for long-running video wallpaper playback.
#[derive(Clone, Debug)]
pub struct PlaybackWatchdog {
    last_pts: Option<i64>,
    last_progress_sec: u64,
    nudged: bool,
    recoveries: u32,
    window_start_sec: u64,
}

impl PlaybackWatchdog {
    pub const NUDGE_AFTER_SECS: u64 = 4;
    pub const RECREATE_AFTER_SECS: u64 = 9;
    pub const INITIAL_LOAD_TIMEOUT_SECS: u64 = 15;
    pub const RECOVERY_WINDOW_SECS: u64 = 300;
    pub const MAX_RECOVERIES_IN_WINDOW: u32 = 4;

    pub fn new(now_sec: u64) -> Self {
        Self {
            last_pts: None,
            last_progress_sec: now_sec,
            nudged: false,
            recoveries: 0,
            window_start_sec: now_sec,
        }
    }

    /// Reset timers on new video, resume from pause/rest, or after completing a recovery.
    pub fn reset_stream(&mut self, now_sec: u64) {
        self.last_pts = None;
        self.last_progress_sec = now_sec;
        self.nudged = false;
    }

    /// Record a freshly rendered video frame. Returns true if PTS actually advanced.
    pub fn on_frame(&mut self, pts: i64, now_sec: u64) -> bool {
        let advanced = self.last_pts != Some(pts);
        if advanced {
            self.last_pts = Some(pts);
            self.last_progress_sec = now_sec;
            self.nudged = false;
        }
        advanced
    }

    /// Evaluate whether active (unpaused) video playback has stalled.
    pub fn check(&mut self, now_sec: u64, has_shown_frame: bool) -> WatchdogAction {
        let idle = now_sec.saturating_sub(self.last_progress_sec);
        let recreate_limit = if has_shown_frame {
            Self::RECREATE_AFTER_SECS
        } else {
            Self::INITIAL_LOAD_TIMEOUT_SECS
        };
        if has_shown_frame && !self.nudged && idle >= Self::NUDGE_AFTER_SECS && idle < recreate_limit {
            self.nudged = true;
            return WatchdogAction::Nudge;
        }
        if idle >= recreate_limit {
            return self.record_recovery(now_sec);
        }
        WatchdogAction::None
    }

    /// Record a recovery attempt (either from stall timeout or `EV_ERROR`) and return whether to recreate or fall back.
    pub fn record_recovery(&mut self, now_sec: u64) -> WatchdogAction {
        if now_sec.saturating_sub(self.window_start_sec) >= Self::RECOVERY_WINDOW_SECS {
            self.window_start_sec = now_sec;
            self.recoveries = 0;
        }
        self.recoveries += 1;
        self.reset_stream(now_sec);
        if self.recoveries > Self::MAX_RECOVERIES_IN_WINDOW {
            WatchdogAction::FallbackScene
        } else {
            WatchdogAction::RecreateDecoder
        }
    }
}

/// Bounded restart backoff used by the guard process when `--play` exits unexpectedly.
#[derive(Clone, Debug)]
pub struct GuardBackoff {
    failures: u32,
    next_retry_sec: u64,
    window_start_sec: u64,
}

impl GuardBackoff {
    pub const MAX_FAILURES: u32 = 5;
    pub const WINDOW_SECS: u64 = 600;
    pub const HEALTHY_RUN_SECS: u64 = 60;

    pub fn new() -> Self {
        Self { failures: 0, next_retry_sec: 0, window_start_sec: 0 }
    }

    pub fn reset(&mut self) {
        self.failures = 0;
        self.next_retry_sec = 0;
        self.window_start_sec = 0;
    }

    /// Record an unexpected player exit. Returns `Some(delay_secs)` to retry or `None` if limit exceeded.
    pub fn on_crash(&mut self, now_sec: u64, run_duration_secs: u64) -> Option<u64> {
        if run_duration_secs >= Self::HEALTHY_RUN_SECS
            || (self.window_start_sec > 0 && now_sec.saturating_sub(self.window_start_sec) >= Self::WINDOW_SECS)
        {
            self.failures = 0;
            self.window_start_sec = now_sec;
        }
        if self.window_start_sec == 0 {
            self.window_start_sec = now_sec;
        }
        self.failures += 1;
        if self.failures > Self::MAX_FAILURES {
            return None;
        }
        let delay = match self.failures {
            1 => 3,
            2 => 10,
            3 => 25,
            _ => 45,
        };
        self.next_retry_sec = now_sec.saturating_add(delay);
        Some(delay)
    }

    pub fn can_start(&self, now_sec: u64) -> bool {
        now_sec >= self.next_retry_sec
    }
}

/// Which part of a picture of `w` x `h` fills `tw` x `th` without empty edges: (left, top, right, bottom) from 0 to 1.
pub fn fill(w: u32, h: u32, tw: u32, th: u32) -> (f32, f32, f32, f32) {
    if w == 0 || h == 0 || tw == 0 || th == 0 {
        return (0.0, 0.0, 1.0, 1.0);
    }
    let (have, want) = (w as f32 / h as f32, tw as f32 / th as f32);
    let (x, y) = if have > want { (want / have, 1.0) } else { (1.0, have / want) };
    ((1.0 - x) / 2.0, (1.0 - y) / 2.0, (1.0 + x) / 2.0, (1.0 + y) / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_moves_only_when_it_is_seen_and_plugged_in() {
        assert_eq!(rest(&Seen::default(), false), None);
        for (s, why) in [
            (Seen { locked: true, ..Default::default() }, Why::Locked),
            (Seen { screen_off: true, ..Default::default() }, Why::ScreenOff),
            (Seen { full_screen: true, ..Default::default() }, Why::FullScreen),
            (Seen { covered: true, ..Default::default() }, Why::Covered),
            (Seen { saver: true, ..Default::default() }, Why::Saver),
            (Seen { on_battery: true, ..Default::default() }, Why::Battery),
        ] {
            assert_eq!(rest(&s, false), Some(why));
        }
        assert_eq!(rest(&Seen { on_battery: true, ..Default::default() }, true), None);
        assert_eq!(rest(&Seen { on_battery: true, saver: true, ..Default::default() }, true), Some(Why::Saver));
    }

    #[test]
    fn focus_aware_pause_modes_work_as_configured() {
        let app_fg = Seen { app_focused: true, ..Default::default() };
        let exp_fg = Seen { app_focused: true, explorer_focused: true, ..Default::default() };
        let idle = Seen { idle: true, ..Default::default() };
        let fs = Seen { full_screen: true, covered: true, app_focused: true, ..Default::default() };

        // Always animate ignores app focus / covered / fullscreen (still respects locked/screen_off/battery).
        assert_eq!(rest_with(&fs, false, PauseMode::Always), None);
        assert_eq!(rest_with(&Seen { locked: true, ..fs }, false, PauseMode::Always), Some(Why::Locked));

        // AppFocused pauses when any app is focused, resumes when desktop is active.
        assert_eq!(rest_with(&app_fg, false, PauseMode::AppFocused), Some(Why::AppFocused));
        assert_eq!(rest_with(&Seen::default(), false, PauseMode::AppFocused), None);

        // ExplorerFocused pauses for File Explorer, keeps animating for other unfocused-covering apps.
        assert_eq!(rest_with(&exp_fg, false, PauseMode::ExplorerFocused), Some(Why::ExplorerFocused));
        assert_eq!(rest_with(&app_fg, false, PauseMode::ExplorerFocused), None);

        // FullscreenOnly animates behind covered/focused windows, pauses in fullscreen.
        assert_eq!(rest_with(&Seen { covered: true, ..Default::default() }, false, PauseMode::FullscreenOnly), None);
        assert_eq!(rest_with(&fs, false, PauseMode::FullscreenOnly), Some(Why::FullScreen));

        // Idle pauses when idle, resumes on input.
        assert_eq!(rest_with(&idle, false, PauseMode::Idle), Some(Why::Idle));
        assert_eq!(rest_with(&Seen::default(), false, PauseMode::Idle), None);
    }

    #[test]
    fn perf_modes_distinctly_shape_pipeline_parameters() {
        let mon4k = (3840, 2160);
        assert_eq!(PerfMode::RamEfficient.surface_size(mon4k, false), (1280, 720));
        assert_eq!(PerfMode::Balanced.surface_size(mon4k, false), (1920, 1080));
        assert_eq!(PerfMode::GpuAccelerated.surface_size(mon4k, false), (3840, 2160));
        assert!(PerfMode::RamEfficient.effective_fps(60) <= 24);
        assert_eq!(PerfMode::Balanced.effective_fps(60), 60, "only saving memory lowers what was chosen");
        assert_eq!(PerfMode::GpuAccelerated.effective_fps(60), 60);
        assert!(PerfMode::RamEfficient.low_latency_decode());
        assert!(!PerfMode::GpuAccelerated.low_latency_decode());
        assert!(PerfMode::RamEfficient.rest_after(PauseAction::Freeze) < PerfMode::GpuAccelerated.rest_after(PauseAction::Freeze));
        assert_eq!(PerfMode::GpuAccelerated.rest_after(PauseAction::Sleep), Duration::from_secs(2));
    }

    #[test]
    fn a_large_window_hides_the_desktop_and_a_small_one_does_not() {
        let screen = (0, 0, 1920, 1200);
        assert!(all_hidden(&[(0, 0, 1920, 1200)], &[screen]));
        assert!(all_hidden(&[(-8, -8, 1928, 1112)], &[screen]), "maximized above a taskbar");
        assert!(!all_hidden(&[(100, 100, 1500, 1000)], &[screen]));
        assert!(!all_hidden(&[(0, 0, 960, 1200), (960, 0, 1920, 1200)], &[screen]), "two halves: the gap can be seen");
        let second = (1920, 0, 3840, 1080);
        assert!(!all_hidden(&[(0, 0, 1920, 1200)], &[screen, second]), "the other screen can be seen");
        assert!(!all_hidden(&[], &[]));
    }

    #[test]
    fn a_video_fills_the_screen_without_empty_edges() {
        assert_eq!(fill(1920, 1080, 1280, 720), (0.0, 0.0, 1.0, 1.0));
        let (l, t, r, b) = fill(1920, 1080, 1920, 1200); // a taller screen: something is cut off at the sides
        assert!((l - 0.05).abs() < 1e-3 && (r - 0.95).abs() < 1e-3 && t == 0.0 && b == 1.0);
        let (l, t, r, b) = fill(1080, 1920, 1920, 1080); // an upright video: above and below
        assert!(l == 0.0 && r == 1.0 && t > 0.3 && b < 0.7);
        assert_eq!(fill(0, 0, 10, 10), (0.0, 0.0, 1.0, 1.0));
    }

    #[test]
    fn watchdog_detects_freeze_nudges_recreates_and_bounds_fallback() {
        let mut wd = PlaybackWatchdog::new(0);
        assert!(wd.on_frame(100, 1));
        assert_eq!(wd.check(4, true), WatchdogAction::None);
        // Frozen for 4 s -> soft nudge once.
        assert_eq!(wd.check(5, true), WatchdogAction::Nudge);
        assert_eq!(wd.check(6, true), WatchdogAction::None);
        // Frozen for 9 s -> recreate decoder.
        assert_eq!(wd.check(10, true), WatchdogAction::RecreateDecoder);
        // If frames resume, timer resets cleanly.
        assert!(wd.on_frame(200, 12));
        assert_eq!(wd.check(15, true), WatchdogAction::None);
        // Exceeding MAX_RECOVERIES_IN_WINDOW triggers scene fallback.
        for t in [30, 50, 70] {
            assert_eq!(wd.record_recovery(t), WatchdogAction::RecreateDecoder);
        }
        assert_eq!(wd.record_recovery(90), WatchdogAction::FallbackScene);
    }

    #[test]
    fn guard_backoff_recovers_with_bounds_and_resets_after_healthy_run() {
        let mut gb = GuardBackoff::new();
        assert_eq!(gb.on_crash(10, 5), Some(3));
        assert!(!gb.can_start(12));
        assert!(gb.can_start(13));
        assert_eq!(gb.on_crash(20, 5), Some(10));
        // Healthy 120 s run resets failure counter.
        assert_eq!(gb.on_crash(200, 120), Some(3));
        // 5 consecutive fast crashes exceed MAX_FAILURES.
        for i in 1..=4 {
            assert!(gb.on_crash(200 + i * 10, 2).is_some());
        }
        assert_eq!(gb.on_crash(260, 2), None);
    }
}
