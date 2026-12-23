//! AetherRS Clock (`aetherclock.exe`).
//! Win11 Mica Clock app with Focus Sessions, Timers, Alarms, Stopwatch (with Laps), and World Clock.

use std::cell::RefCell;
use std::time::Duration;
use windows::Win32::System::SystemInformation::GetTickCount64;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, HDC, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::Shell::ExtractIconExW;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::aether_settings::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, restore_window, save_window, settings_msg, want_dark};
use crate::wide::{pcw, to_wide_z};

const CLASS: &str = "AetherRSClock";
const TIMER_TICK: usize = 1;

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let (r, g, b) = crate::app_frame::adaptive_accent(want_dark());
    rgba(r, g, b, 1.0)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Focus,
    Timer,
    Alarm,
    Stopwatch,
    World,
}

impl Page {
    fn all() -> [Page; 5] {
        [Page::Focus, Page::Timer, Page::Alarm, Page::Stopwatch, Page::World]
    }
    fn label(self) -> &'static str {
        match self {
            Page::Focus => "Focus sessions",
            Page::Timer => "Timer",
            Page::Alarm => "Alarm",
            Page::Stopwatch => "Stopwatch",
            Page::World => "World clock",
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Page::Focus => "\u{E706}",
            Page::Timer => "\u{E916}",
            Page::Alarm => "\u{E823}",
            Page::Stopwatch => "\u{E916}",
            Page::World => "\u{E909}",
        }
    }
}

/// Whether an alarm rings at this check. It rings once per day (`last_fired`), at its minute or on the
/// first check after its minute was passed. The second case covers a minute skipped by a slow tick and
/// a time that a DST change jumped over.
fn alarm_due(alarm_min: u32, prev_min: Option<u32>, now_min: u32, last_fired: u32, today: u32) -> bool {
    if last_fired == today {
        return false;
    }
    if now_min == alarm_min {
        return true;
    }
    matches!(prev_min, Some(p) if p < alarm_min && alarm_min < now_min)
}

/// Milliseconds since boot. Unlike Instant, this keeps counting through sleep, so a timer that
/// spans a sleep finishes on wake.
fn now_ms() -> u64 {
    unsafe { GetTickCount64() }
}

struct TimerItem {
    name: String,
    total_ms: u64,
    rem_ms: u64,
    running: bool,
    last_tick: Option<u64>,
    finished: bool,
}

impl TimerItem {
    fn new(name: &str, secs: u64) -> Self {
        Self {
            name: name.into(),
            total_ms: secs * 1000,
            rem_ms: secs * 1000,
            running: false,
            last_tick: None,
            finished: false,
        }
    }
    fn tick(&mut self, now: u64) -> bool {
        if !self.running {
            return false;
        }
        let dt = self.last_tick.map(|t| now.saturating_sub(t)).unwrap_or(0);
        self.last_tick = Some(now);
        if dt >= self.rem_ms {
            self.rem_ms = 0;
            self.running = false;
            self.finished = true;
            return true;
        }
        self.rem_ms -= dt;
        false
    }
}

struct AlarmItem {
    hour: u16,
    minute: u16,
    label: String,
    enabled: bool,
    /// Year, month and day (YYYYMMDD) of the last firing, so the same day is not repeated.
    last_fired: u32,
}

struct WorldCity {
    city: &'static str,
    region: &'static str,
    utc_offset_min: i32,
}

const CITIES: &[WorldCity] = &[
    WorldCity { city: "Jakarta", region: "Indonesia (WIB)", utc_offset_min: 7 * 60 },
    WorldCity { city: "Singapore", region: "Singapore (SGT)", utc_offset_min: 8 * 60 },
    WorldCity { city: "Tokyo", region: "Japan (JST)", utc_offset_min: 9 * 60 },
    WorldCity { city: "Sydney", region: "Australia (AEDT)", utc_offset_min: 11 * 60 },
    WorldCity { city: "London", region: "United Kingdom (UTC)", utc_offset_min: 0 },
    WorldCity { city: "New York", region: "United States (EST)", utc_offset_min: -5 * 60 },
    WorldCity { city: "San Francisco", region: "United States (PST)", utc_offset_min: -8 * 60 },
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    Nav(Page),
    FocusMinus,
    FocusPlus,
    FocusEdit,
    RestMinus,
    RestPlus,
    RestEdit,
    FocusPhaseSwitch,
    FocusPreset(u64, u64),
    FocusToggle,
    FocusReset,
    TimerToggle(usize),
    TimerReset(usize),
    TimerDelete(usize),
    TimerAdd(u64),
    AlarmToggle(usize),
    AlarmDelete(usize),
    AlarmAddHour(i32),
    AlarmAddMin(i32),
    AlarmCreate,
    SwToggle,
    SwLap,
    SwReset,
    DismissBanner,
}

struct ClockFonts {
    scale: f32,
    h1: Font,
    big: Font,
    med: Font,
    body: Font,
    sub: Font,
    /// Centered label inside the focus ring.
    ring: Font,
    btn: Font,
    ico: Font,
}

impl ClockFonts {
    fn new(scale: f32) -> Self {
        Self {
            scale,
            h1: Font::new("Segoe UI Variable Display", 22.0, 600, false, scale),
            big: Font::new("Segoe UI Variable Display", 44.0, 600, true, scale),
            med: Font::new("Segoe UI Variable Display", 24.0, 600, false, scale),
            body: Font::new("Segoe UI Variable Text", 13.0, 500, false, scale),
            sub: Font::new("Segoe UI Variable Text", 11.5, 400, false, scale),
            ring: Font::new("Segoe UI Variable Text", 11.5, 400, true, scale),
            btn: Font::new("Segoe UI Variable Text", 12.5, 600, true, scale),
            ico: Font::new("Segoe Fluent Icons", 14.0, 400, true, scale),
        }
    }
}

struct AppState {
    hwnd: HWND,
    dark: bool,
    accent: Color,
    scale: f32,
    w: f32,
    h: f32,
    page: Page,
    // Cached DIB canvas & fonts (resized/rebuilt only on WM_SIZE / WM_DPICHANGED)
    cv: Option<Canvas>,
    fonts: ClockFonts,
    // Adaptive timer tracking
    timer_ms: u32,
    last_min: (u16, u16),
    island_active: bool,
    island_last_sec: u64,
    // Focus session (Pomodoro: flexible focus + rest minutes)
    focus_mins: u64,
    rest_mins: u64,
    focus_is_rest: bool,
    focus_rem_ms: u64,
    focus_running: bool,
    focus_last: Option<u64>,
    // Minute of the previous alarm check, to see whether an alarm time was jumped over.
    alarm_prev_min: Option<u32>,
    focus_done_today: u32,
    // Timers
    timers: Vec<TimerItem>,
    // Alarms
    alarms: Vec<AlarmItem>,
    new_alarm_h: u16,
    new_alarm_m: u16,
    // Stopwatch
    sw_elapsed: Duration,
    sw_running: bool,
    sw_started: Option<u64>,
    sw_laps: Vec<(Duration, Duration)>, // (split, total)
    // Banner when timer/alarm completes
    banner: Option<String>,
    /// First row shown in the timer, alarm and lap lists (mouse wheel).
    top_row: usize,
    hover: Option<usize>,
    hits: Vec<(Rect, Hit)>,
    tracking: bool,
    persist_state: bool,
    msg_settings: u32,
}

thread_local! {
    static STATE: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
}

fn fmt_hms(ms: u64) -> String {
    let total_s = (ms + 999) / 1000;
    let h = total_s / 3600;
    let m = (total_s % 3600) / 60;
    let s = total_s % 60;
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn fmt_sw(d: Duration) -> String {
    let ms = d.as_millis() as u64;
    let cs = (ms / 10) % 100;
    let s = (ms / 1000) % 60;
    let m = (ms / 60_000) % 60;
    let h = ms / 3_600_000;
    format!("{h:02}:{m:02}:{s:02}.{cs:02}")
}

fn ring_alert() {
    if crate::reg::get_dword(crate::reg::OUR_KEY, "MediaMuted") == Some(1) {
        return;
    }
    let _ = unsafe { windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_ICONINFORMATION) };
}

fn draw_ring(c: &Canvas, cx: f32, cy: f32, r: f32, frac: f32, track: Color, fill: Color) {
    let steps = 180usize;
    let active = ((frac.clamp(0.0, 1.0) * steps as f32).round() as usize).min(steps);
    for i in 0..steps {
        let a = -std::f32::consts::FRAC_PI_2 + (i as f32 / steps as f32) * std::f32::consts::TAU;
        let col = if i < active { fill } else { track };
        c.circle(cx + r * a.cos(), cy + r * a.sin(), 3.6, col);
    }
}

impl AppState {
    fn sw_current(&self) -> Duration {
        if self.sw_running {
            self.sw_elapsed + self.sw_started.map(|s| Duration::from_millis(now_ms().saturating_sub(s))).unwrap_or_default()
        } else {
            self.sw_elapsed
        }
    }

    /// What agents can ask: `list`, `timer` (starts at once) or `alarm`.
    fn agent(&mut self, q: &crate::agent::json::Json) -> Result<crate::agent::json::Json, String> {
        use crate::agent::json::Json;
        let name = q.get("name").str().map(|n| n.trim().chars().take(60).collect::<String>()).filter(|n| !n.is_empty());
        match q.get("cmd").str().unwrap_or("") {
            "list" => {}
            "timer" => {
                let min = q.get("minutes").int().filter(|m| (1..=1440).contains(m)).ok_or("A timer takes 1 to 1440 minutes")? as u64;
                let mut t = TimerItem::new(&name.unwrap_or_else(|| format!("{min} min timer")), min * 60);
                t.running = true;
                t.last_tick = Some(now_ms());
                self.timers.push(t);
                self.page = Page::Timer;
            }
            "alarm" => {
                let (hour, minute) = q.get("time").str().and_then(parse_time).ok_or("Give the time as 07:30 or 19:05")?;
                let label = name.unwrap_or_else(|| format!("Alarm {}", self.alarms.len() + 1));
                self.alarms.push(AlarmItem { hour, minute, label, enabled: true, last_fired: 0 });
                self.page = Page::Alarm;
            }
            other => return Err(format!("Unknown request '{other}'")),
        }
        save_clock_state(&self.timers, &self.alarms, self.focus_mins);
        self.sync_timer();
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
        let timers = self.timers.iter().map(|t| {
            Json::obj([("name", t.name.as_str().into()), ("seconds_left", ((t.rem_ms / 1000) as i64).into()), ("running", t.running.into())])
        });
        let alarms = self.alarms.iter().map(|a| {
            Json::obj([("time", format!("{:02}:{:02}", a.hour, a.minute).into()), ("name", a.label.as_str().into()), ("on", a.enabled.into())])
        });
        Ok(Json::obj([
            ("clock_open", true.into()),
            ("timers", Json::Arr(timers.collect())),
            ("alarms", Json::Arr(alarms.collect())),
        ]))
    }

    /// Adjust TIMER_TICK cadence to match active work (~0% idle CPU when paused).
    fn sync_timer(&mut self) {
        let want_ms: u32 = if self.sw_running {
            50
        } else if self.focus_running || self.timers.iter().any(|t| t.running) {
            1000
        } else {
            let lt = unsafe { GetLocalTime() };
            let secs_left = (60u32).saturating_sub(lt.wSecond as u32).max(1);
            secs_left * 1000
        };
        // For minute-aligned idle one-shot waits, always reprogram; for 50/1000 ms, only change on transition.
        if want_ms > 1000 || self.timer_ms != want_ms {
            self.timer_ms = want_ms;
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_TICK, want_ms, None);
            }
        }
    }

    /// Publish active Focus/Timer countdown to Aether Island (best-effort, non-blocking).
    fn sync_island(&mut self, force_end: bool) {
        let active_info: Option<(&str, u64, u64)> = if force_end {
            None
        } else if self.focus_running {
            let mins = if self.focus_is_rest { self.rest_mins } else { self.focus_mins };
            let title = if self.focus_is_rest { "Rest Break" } else { "Focus Session" };
            Some((title, self.focus_rem_ms, (mins * 60_000).max(1)))
        } else if let Some(t) = self.timers.iter().find(|t| t.running) {
            Some((t.name.as_str(), t.rem_ms, t.total_ms.max(1)))
        } else {
            None
        };

        if let Some((title, rem_ms, total_ms)) = active_info {
            let rem_sec = (rem_ms + 999) / 1000;
            if !self.island_active || rem_sec != self.island_last_sec {
                self.island_active = true;
                self.island_last_sec = rem_sec;
                let frac = (1.0 - (rem_ms as f32 / total_ms as f32)).clamp(0.0, 1.0);
                let act = aether_island_sdk::Activity::new("aetherclock:timer", "Aether Clock", title)
                    .category(aether_island_sdk::ActivityCategory::Timer)
                    .priority(aether_island_sdk::ActivityPriority::High)
                    .subtitle(format!("{} remaining", fmt_hms(rem_ms)))
                    .badge(fmt_hms(rem_ms))
                    .progress(frac)
                    .transient_ms(4000)
                    .deep_link("app:clock");
                let _ = aether_island_sdk::send_to_island(&aether_island_sdk::WireMessage::Upsert(act));
            }
        } else if self.island_active {
            self.island_active = false;
            self.island_last_sec = u64::MAX;
            let _ = aether_island_sdk::send_to_island(&aether_island_sdk::WireMessage::Dismiss {
                id: "aetherclock:timer".into(),
            });
        }
    }

    fn tick(&mut self) -> bool {
        let now = now_ms();
        let mut dirty = false;
        if self.focus_running {
            let dt = self.focus_last.map(|t| now.saturating_sub(t)).unwrap_or(0);
            self.focus_last = Some(now);
            if dt >= self.focus_rem_ms {
                self.focus_running = false;
                if self.focus_is_rest {
                    self.focus_is_rest = false;
                    self.focus_rem_ms = self.focus_mins * 60_000;
                    self.banner = Some("Rest break finished! Ready for next focus session.".into());
                } else {
                    self.focus_done_today += 1;
                    self.focus_is_rest = true;
                    self.focus_rem_ms = self.rest_mins * 60_000;
                    self.banner = Some(format!("Focus complete! Starting {} min rest break.", self.rest_mins));
                    self.focus_running = true;
                    self.focus_last = Some(now);
                }
                ring_alert();
            } else {
                self.focus_rem_ms -= dt;
            }
            dirty = true;
        }
        for t in &mut self.timers {
            if t.running {
                if t.tick(now) {
                    self.banner = Some(format!("Timer finished: {}", t.name));
                    ring_alert();
                }
                dirty = true;
            }
        }
        if self.sw_running {
            dirty = true;
        }
        let lt = unsafe { GetLocalTime() };
        let today_key = lt.wYear as u32 * 10000 + lt.wMonth as u32 * 100 + lt.wDay as u32;
        let now_min = lt.wHour as u32 * 60 + lt.wMinute as u32;
        let prev_min = self.alarm_prev_min.replace(now_min);
        for a in &mut self.alarms {
            let alarm_min = a.hour as u32 * 60 + a.minute as u32;
            if a.enabled && alarm_due(alarm_min, prev_min, now_min, a.last_fired, today_key) {
                a.last_fired = today_key;
                self.banner = Some(format!("Alarm {:02}:{:02} — {}", a.hour, a.minute, a.label));
                ring_alert();
                dirty = true;
            }
        }
        let cur_min = (lt.wHour, lt.wMinute);
        if cur_min != self.last_min {
            self.last_min = cur_min;
            if self.page == Page::World || self.page == Page::Alarm {
                dirty = true;
            }
        }
        self.sync_island(false);
        self.sync_timer();
        dirty
    }

    fn paint(&mut self, hdc: HDC) {
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        if self.cv.as_ref().map_or(true, |cv| cv.w != pw || cv.h != ph || (cv.scale - self.scale).abs() > 0.001) {
            self.cv = Canvas::new(pw, ph, self.scale);
        }
        if (self.fonts.scale - self.scale).abs() > 0.001 {
            self.fonts = ClockFonts::new(self.scale);
        }
        let sw_cur = self.sw_current();
        let Some(c) = self.cv.as_ref() else { return };
        c.set_mica(true);
        c.clear_transparent();
        let mut hits: Vec<(Rect, Hit)> = Vec::new();

        let dark = self.dark;
        let text = if dark { rgba(245, 245, 248, 1.0) } else { rgba(24, 24, 28, 1.0) };
        let sub = if dark { rgba(168, 172, 182, 1.0) } else { rgba(96, 100, 110, 1.0) };
        let card = if dark { rgba(40, 40, 46, 0.74) } else { rgba(255, 255, 255, 0.84) };
        let border = if dark { rgba(255, 255, 255, 0.08) } else { rgba(0, 0, 0, 0.08) };
        let btn_bg = if dark { rgba(255, 255, 255, 0.08) } else { rgba(255, 255, 255, 0.90) };
        let btn_hov = if dark { rgba(255, 255, 255, 0.14) } else { rgba(240, 240, 245, 0.98) };
        let track = if dark { rgba(255, 255, 255, 0.10) } else { rgba(0, 0, 0, 0.10) };

        let f_h1 = &self.fonts.h1;
        let f_big = &self.fonts.big;
        let f_med = &self.fonts.med;
        let f_body = &self.fonts.body;
        let f_sub = &self.fonts.sub;
        let f_ring = &self.fonts.ring;
        let f_btn = &self.fonts.btn;
        let f_ico = &self.fonts.ico;

        // Left navigation rail (180 DIP)
        let nav_w = 180.0f32;
        for (i, p) in Page::all().into_iter().enumerate() {
            let r = Rect { left: 10.0, top: 16.0 + i as f32 * 40.0, right: nav_w - 10.0, bottom: 50.0 + i as f32 * 40.0 };
            let idx = hits.len();
            let active = self.page == p;
            if active || self.hover == Some(idx) {
                c.fill(r, 6.0, if active { btn_hov } else { btn_bg });
            }
            if active {
                c.fill(Rect { left: r.left + 2.0, top: r.top + 8.0, right: r.left + 5.0, bottom: r.bottom - 8.0 }, 1.5, self.accent);
            }
            c.text(p.icon(), &f_ico, Rect { left: r.left + 10.0, top: r.top + 8.0, right: r.left + 32.0, bottom: r.bottom - 6.0 }, if active { self.accent } else { sub });
            c.text(p.label(), &f_body, Rect { left: r.left + 38.0, top: r.top + 8.0, right: r.right - 8.0, bottom: r.bottom - 6.0 }, if active { text } else { sub });
            hits.push((r, Hit::Nav(p)));
        }

        // Content area
        let cx0 = nav_w + 14.0;
        let cw = (self.w - cx0 - 20.0).max(200.0);
        let mut cy = 16.0f32;

        if let Some(msg) = &self.banner {
            let br = Rect { left: cx0, top: cy, right: cx0 + cw, bottom: cy + 36.0 };
            c.fill(br, 6.0, self.accent);
            c.text(msg, &f_body, Rect { left: br.left + 12.0, top: br.top + 9.0, right: br.right - 80.0, bottom: br.bottom - 6.0 }, rgba(255, 255, 255, 1.0));
            let dr = Rect { left: br.right - 72.0, top: br.top + 5.0, right: br.right - 8.0, bottom: br.bottom - 5.0 };
            c.fill(dr, 4.0, rgba(0, 0, 0, 0.24));
            c.text("Dismiss", &f_btn, dr, rgba(255, 255, 255, 1.0));
            hits.push((dr, Hit::DismissBanner));
            cy += 46.0;
        }

        c.text(self.page.label(), &f_h1, Rect { left: cx0, top: cy, right: cx0 + cw, bottom: cy + 34.0 }, text);
        cy += 44.0;

        let hover = self.hover;
        let accent = self.accent;
        let draw_btn = |hits: &mut Vec<(Rect, Hit)>, r: Rect, lbl: &str, primary: bool, hit: Hit| {
            let idx = hits.len();
            let hov = hover == Some(idx);
            let bg = if primary { accent } else if hov { btn_hov } else { btn_bg };
            c.fill(r, 6.0, bg);
            if !primary {
                c.stroke(r, 6.0, border, 1.0);
            }
            c.text(lbl, &f_btn, r, if primary { rgba(255, 255, 255, 1.0) } else { text });
            hits.push((r, hit));
        };

        // Lists move by whole rows. Returns the first row to draw; a thin bar on the right shows the place.
        let mut top_row = self.top_row;
        let mut list_from = |rows: usize, y: f32, row_h: f32, bottom: f32| -> usize {
            let fit = (((bottom - y) / row_h).floor().max(1.0)) as usize;
            top_row = top_row.min(rows.saturating_sub(fit));
            if rows > fit {
                let (track_h, x) = (bottom - y, cx0 + cw + 8.0);
                let len = (track_h * fit as f32 / rows as f32).max(24.0);
                let at = y + (track_h - len) * top_row as f32 / (rows - fit) as f32;
                c.fill(Rect { left: x, top: at, right: x + 4.0, bottom: at + len }, 2.0, sub);
            }
            top_row
        };

        match self.page {
            Page::Focus => {
                let card_r = Rect { left: cx0, top: cy, right: cx0 + cw, bottom: self.h - 20.0 };
                c.fill(card_r, 10.0, card);
                c.stroke(card_r, 10.0, border, 1.0);

                let mid_x = (card_r.left + card_r.right) * 0.5;
                // The ring takes the height that is left; the buttons take the width that is there.
                let ring = ((card_r.bottom - card_r.top - 206.0) * 0.5).clamp(56.0, 104.0);
                let k = ((card_r.right - card_r.left - 28.0) / 420.0).min(1.0);
                let at = |off: f32| mid_x + off * k;
                let ring_y = card_r.top + ring + 18.0;
                let phase_mins = if self.focus_is_rest { self.rest_mins } else { self.focus_mins };
                let total = (phase_mins * 60 * 1000).max(1) as f32;
                let frac = self.focus_rem_ms as f32 / total;
                let ring_col = if self.focus_is_rest { rgba(46, 196, 128, 1.0) } else { self.accent };
                draw_ring(&c, mid_x, ring_y, ring, frac, track, ring_col);
                c.text(
                    if self.focus_is_rest { "REST" } else { "FOCUS" },
                    f_ring,
                    Rect { left: mid_x - 60.0, top: ring_y - 46.0, right: mid_x + 60.0, bottom: ring_y - 26.0 },
                    ring_col,
                );
                c.text(
                    &fmt_hms(self.focus_rem_ms),
                    &f_big,
                    Rect { left: mid_x - 100.0, top: ring_y - 26.0, right: mid_x + 100.0, bottom: ring_y + 30.0 },
                    text,
                );

                // Focus & Rest flexible controls (click value to type any duration 1..999m)
                let dur_y = ring_y + ring + 16.0;
                draw_btn(&mut hits, Rect { left: at(-210.0), top: dur_y, right: at(-166.0), bottom: dur_y + 30.0 }, "-5m", false, Hit::FocusMinus);
                draw_btn(&mut hits, Rect { left: at(-162.0), top: dur_y, right: at(-56.0), bottom: dur_y + 30.0 }, &format!("Focus {}m", self.focus_mins), false, Hit::FocusEdit);
                draw_btn(&mut hits, Rect { left: at(-52.0), top: dur_y, right: at(-8.0), bottom: dur_y + 30.0 }, "+5m", false, Hit::FocusPlus);

                draw_btn(&mut hits, Rect { left: at(8.0), top: dur_y, right: at(52.0), bottom: dur_y + 30.0 }, "-1m", false, Hit::RestMinus);
                draw_btn(&mut hits, Rect { left: at(56.0), top: dur_y, right: at(162.0), bottom: dur_y + 30.0 }, &format!("Rest {}m", self.rest_mins), false, Hit::RestEdit);
                draw_btn(&mut hits, Rect { left: at(166.0), top: dur_y, right: at(210.0), bottom: dur_y + 30.0 }, "+1m", false, Hit::RestPlus);

                // Quick presets + phase toggle
                let pre_y = dur_y + 38.0;
                draw_btn(&mut hits, Rect { left: at(-180.0), top: pre_y, right: at(-98.0), bottom: pre_y + 26.0 }, "25 / 5", false, Hit::FocusPreset(25, 5));
                draw_btn(&mut hits, Rect { left: at(-90.0), top: pre_y, right: at(-8.0), bottom: pre_y + 26.0 }, "50 / 10", false, Hit::FocusPreset(50, 10));
                draw_btn(&mut hits, Rect { left: at(0.0), top: pre_y, right: at(82.0), bottom: pre_y + 26.0 }, "90 / 20", false, Hit::FocusPreset(90, 20));
                draw_btn(
                    &mut hits,
                    Rect { left: at(90.0), top: pre_y, right: at(180.0), bottom: pre_y + 26.0 },
                    if self.focus_is_rest { "To Focus" } else { "To Rest" },
                    false,
                    Hit::FocusPhaseSwitch,
                );

                let act_y = pre_y + 36.0;
                draw_btn(
                    &mut hits,
                    Rect { left: at(-135.0), top: act_y, right: at(15.0), bottom: act_y + 36.0 },
                    if self.focus_running { "Pause" } else if self.focus_is_rest { "Start rest" } else { "Start focus" },
                    true,
                    Hit::FocusToggle,
                );
                draw_btn(&mut hits, Rect { left: at(25.0), top: act_y, right: at(135.0), bottom: act_y + 36.0 }, "Reset", false, Hit::FocusReset);

                let daily = format!("Completed today: {} focus session{}", self.focus_done_today, if self.focus_done_today == 1 { "" } else { "s" });
                c.text(&daily, &f_sub, Rect { left: card_r.left + 16.0, top: act_y + 42.0, right: card_r.right - 16.0, bottom: act_y + 60.0 }, sub);
            }
            Page::Timer => {
                // Quick-add timer buttons
                for (i, (lbl, secs)) in [("+ 1 min", 60u64), ("+ 5 min", 300), ("+ 10 min", 600), ("+ 25 min", 1500)].into_iter().enumerate() {
                    let r = Rect { left: cx0 + i as f32 * 96.0, top: cy, right: cx0 + i as f32 * 96.0 + 88.0, bottom: cy + 30.0 };
                    draw_btn(&mut hits, r, lbl, false, Hit::TimerAdd(secs));
                }
                cy += 42.0;

                let cols = if cw >= 520.0 { 2 } else { 1 };
                let card_w = (cw - (cols as f32 - 1.0) * 12.0) / cols as f32;
                let card_h = 166.0;
                let first = list_from(self.timers.len().div_ceil(cols), cy, card_h + 12.0, self.h + 2.0);
                for (i, t) in self.timers.iter().enumerate().skip(first * cols) {
                    let col = i % cols;
                    let row = i / cols - first;
                    let x = cx0 + col as f32 * (card_w + 12.0);
                    let y = cy + row as f32 * (card_h + 12.0);
                    if y + card_h > self.h - 10.0 {
                        break;
                    }
                    let r = Rect { left: x, top: y, right: x + card_w, bottom: y + card_h };
                    c.fill(r, 10.0, card);
                    c.stroke(r, 10.0, border, 1.0);
                    c.text(&t.name, &f_body, Rect { left: r.left + 14.0, top: r.top + 10.0, right: r.right - 40.0, bottom: r.top + 30.0 }, text);
                    draw_btn(&mut hits, Rect { left: r.right - 34.0, top: r.top + 8.0, right: r.right - 8.0, bottom: r.top + 32.0 }, "\u{2715}", false, Hit::TimerDelete(i));

                    let frac = t.rem_ms as f32 / t.total_ms.max(1) as f32;
                    c.text(&fmt_hms(t.rem_ms), &f_med, Rect { left: r.left + 14.0, top: r.top + 42.0, right: r.right - 14.0, bottom: r.top + 78.0 }, text);
                    let bar = Rect { left: r.left + 14.0, top: r.top + 88.0, right: r.right - 14.0, bottom: r.top + 96.0 };
                    c.fill(bar, 4.0, track);
                    let fw = (bar.right - bar.left) * frac.clamp(0.0, 1.0);
                    if fw > 2.0 {
                        c.fill(Rect { left: bar.left, top: bar.top, right: bar.left + fw, bottom: bar.bottom }, 4.0, self.accent);
                    }
                    draw_btn(
                        &mut hits,
                        Rect { left: r.left + 14.0, top: r.bottom - 46.0, right: r.left + card_w * 0.54, bottom: r.bottom - 14.0 },
                        if t.running { "Pause" } else { "Start" },
                        true,
                        Hit::TimerToggle(i),
                    );
                    draw_btn(
                        &mut hits,
                        Rect { left: r.left + card_w * 0.58, top: r.bottom - 46.0, right: r.right - 14.0, bottom: r.bottom - 14.0 },
                        "Reset",
                        false,
                        Hit::TimerReset(i),
                    );
                }
            }
            Page::Alarm => {
                // Quick add alarm bar
                let add_r = Rect { left: cx0, top: cy, right: cx0 + cw, bottom: cy + 52.0 };
                c.fill(add_r, 8.0, card);
                c.stroke(add_r, 8.0, border, 1.0);
                c.text(
                    &format!("{:02}:{:02}", self.new_alarm_h, self.new_alarm_m),
                    &f_med,
                    Rect { left: add_r.left + 16.0, top: add_r.top + 10.0, right: add_r.left + 110.0, bottom: add_r.bottom - 8.0 },
                    text,
                );
                // Narrow window: a shorter label, and the step buttons move closer together.
                let wide = cw >= 446.0;
                let add_w = if wide { 106.0 } else { 58.0 };
                let k = ((cw - 110.0 - add_w - 20.0) / 200.0).clamp(0.6, 1.0);
                for (lbl, from, to, hit) in [
                    ("-1h", 6.0, 48.0, Hit::AlarmAddHour(-1)),
                    ("+1h", 54.0, 96.0, Hit::AlarmAddHour(1)),
                    ("-5m", 106.0, 150.0, Hit::AlarmAddMin(-5)),
                    ("+5m", 156.0, 200.0, Hit::AlarmAddMin(5)),
                ] {
                    let left = add_r.left + 110.0;
                    draw_btn(&mut hits, Rect { left: left + from * k, top: add_r.top + 11.0, right: left + to * k, bottom: add_r.bottom - 11.0 }, lbl, false, hit);
                }
                draw_btn(&mut hits, Rect { left: add_r.right - 12.0 - add_w, top: add_r.top + 11.0, right: add_r.right - 12.0, bottom: add_r.bottom - 11.0 }, if wide { "+ Add alarm" } else { "Add" }, true, Hit::AlarmCreate);
                cy += 64.0;

                let first = list_from(self.alarms.len(), cy, 68.0, self.h - 6.0);
                for (i, a) in self.alarms.iter().enumerate().skip(first) {
                    let y = cy + (i - first) as f32 * 68.0;
                    let r = Rect { left: cx0, top: y, right: cx0 + cw, bottom: y + 60.0 };
                    if r.bottom > self.h - 14.0 {
                        break;
                    }
                    c.fill(r, 8.0, card);
                    c.stroke(r, 8.0, border, 1.0);
                    c.text(&format!("{:02}:{:02}", a.hour, a.minute), &f_med, Rect { left: r.left + 16.0, top: r.top + 8.0, right: r.left + 130.0, bottom: r.top + 42.0 }, if a.enabled { text } else { sub });
                    c.text(&a.label, &f_sub, Rect { left: r.left + 134.0, top: r.top + 20.0, right: r.right - 120.0, bottom: r.top + 42.0 }, sub);

                    // Toggle pill
                    let tr = Rect { left: r.right - 104.0, top: r.top + 18.0, right: r.right - 56.0, bottom: r.top + 42.0 };
                    c.fill(tr, 12.0, if a.enabled { self.accent } else { track });
                    let kx = if a.enabled { tr.right - 12.0 } else { tr.left + 12.0 };
                    c.circle(kx, (tr.top + tr.bottom) * 0.5, 8.0, rgba(255, 255, 255, 1.0));
                    hits.push((tr, Hit::AlarmToggle(i)));

                    draw_btn(&mut hits, Rect { left: r.right - 44.0, top: r.top + 16.0, right: r.right - 14.0, bottom: r.top + 44.0 }, "\u{2715}", false, Hit::AlarmDelete(i));
                }
            }
            Page::Stopwatch => {
                let card_r = Rect { left: cx0, top: cy, right: cx0 + cw, bottom: self.h - 20.0 };
                c.fill(card_r, 10.0, card);
                c.stroke(card_r, 10.0, border, 1.0);
                c.text(&fmt_sw(sw_cur), &f_big, Rect { left: card_r.left + 16.0, top: card_r.top + 24.0, right: card_r.right - 16.0, bottom: card_r.top + 92.0 }, text);

                let mid = (card_r.left + card_r.right) * 0.5;
                let by = card_r.top + 108.0;
                draw_btn(&mut hits, Rect { left: mid - 154.0, top: by, right: mid - 46.0, bottom: by + 36.0 }, if self.sw_running { "Pause" } else { "Start" }, true, Hit::SwToggle);
                draw_btn(&mut hits, Rect { left: mid - 36.0, top: by, right: mid + 54.0, bottom: by + 36.0 }, "Lap", false, Hit::SwLap);
                draw_btn(&mut hits, Rect { left: mid + 64.0, top: by, right: mid + 154.0, bottom: by + 36.0 }, "Reset", false, Hit::SwReset);

                let mut ly = by + 54.0;
                if !self.sw_laps.is_empty() {
                    c.text("Lap", &f_sub, Rect { left: card_r.left + 20.0, top: ly, right: card_r.left + 90.0, bottom: ly + 20.0 }, sub);
                    c.text("Split", &f_sub, Rect { left: card_r.left + 120.0, top: ly, right: card_r.left + 260.0, bottom: ly + 20.0 }, sub);
                    c.text("Total", &f_sub, Rect { left: card_r.left + 270.0, top: ly, right: card_r.right - 20.0, bottom: ly + 20.0 }, sub);
                    ly += 24.0;
                    let first = list_from(self.sw_laps.len(), ly, 26.0, card_r.bottom - 10.0);
                    for (idx, (split, total)) in self.sw_laps.iter().enumerate().skip(first) {
                        if ly + 26.0 > card_r.bottom - 10.0 {
                            break;
                        }
                        let num = self.sw_laps.len() - idx;
                        c.text(&format!("#{num}"), &f_body, Rect { left: card_r.left + 20.0, top: ly, right: card_r.left + 90.0, bottom: ly + 22.0 }, text);
                        c.text(&fmt_sw(*split), &f_body, Rect { left: card_r.left + 120.0, top: ly, right: card_r.left + 260.0, bottom: ly + 22.0 }, text);
                        c.text(&fmt_sw(*total), &f_sub, Rect { left: card_r.left + 270.0, top: ly + 1.0, right: card_r.right - 20.0, bottom: ly + 22.0 }, sub);
                        ly += 26.0;
                    }
                }
            }
            Page::World => {
                let utc = unsafe { GetSystemTime() };
                let utc_min = utc.wHour as i32 * 60 + utc.wMinute as i32;
                let loc = unsafe { GetLocalTime() };
                let loc_min = loc.wHour as i32 * 60 + loc.wMinute as i32;
                let mut local_off = loc_min - utc_min;
                if local_off > 720 { local_off -= 1440; }
                if local_off < -720 { local_off += 1440; }

                for (i, city) in CITIES.iter().enumerate() {
                    let r = Rect { left: cx0, top: cy + i as f32 * 58.0, right: cx0 + cw, bottom: cy + i as f32 * 58.0 + 50.0 };
                    if r.bottom > self.h - 12.0 {
                        break;
                    }
                    c.fill(r, 8.0, card);
                    c.stroke(r, 8.0, border, 1.0);
                    let mut m = utc_min + city.utc_offset_min;
                    let day_tag = if m < 0 { m += 1440; "Yesterday" } else if m >= 1440 { m -= 1440; "Tomorrow" } else { "Today" };
                    let hh = (m / 60) as u32;
                    let mm = (m % 60) as u32;
                    let diff_h = (city.utc_offset_min - local_off) as f32 / 60.0;
                    let diff_s = if diff_h.abs() < 0.01 {
                        "Local time".into()
                    } else if diff_h > 0.0 {
                        format!("{day_tag}, +{diff_h:.0} hrs")
                    } else {
                        format!("{day_tag}, {diff_h:.0} hrs")
                    };
                    c.text(city.city, &f_body, Rect { left: r.left + 16.0, top: r.top + 7.0, right: r.left + 260.0, bottom: r.top + 26.0 }, text);
                    c.text(&format!("{}  \u{2022}  {diff_s}", city.region), &f_sub, Rect { left: r.left + 16.0, top: r.top + 26.0, right: r.right - 120.0, bottom: r.top + 44.0 }, sub);
                    let ts = format!("{hh:02}:{mm:02}");
                    let tw = c.text_w(&ts, &f_med) + 6.0;
                    c.text(&ts, &f_med, Rect { left: r.right - 16.0 - tw, top: r.top + 9.0, right: r.right - 16.0, bottom: r.bottom - 6.0 }, text);
                }
            }
        }

        self.top_row = top_row;
        self.hits = hits;
        if let Some(c) = self.cv.as_ref() {
            c.blit(hdc);
        }
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<usize> {
        for (i, &(r, _)) in self.hits.iter().enumerate().rev() {
            if x >= r.left && x <= r.right && y >= r.top && y <= r.bottom {
                return Some(i);
            }
        }
        None
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_GETMINMAXINFO {
        crate::app_frame::keep_min_size(h, lp, 560.0, 440.0);
        return LRESULT(0);
    }
    // Windows can send a message while an earlier one is still using the state (a resize that repaints a
    // child, for example). It gets the default handling instead of ending the app.
    if STATE.with(|c| c.try_borrow().is_err()) {
        return crate::app_frame::busy_message(h, msg, wp, lp);
    }
    if msg == WM_COPYDATA && crate::agent::link::take(h, wp, lp, MSG_AGENT) {
        return LRESULT(1);
    }
    if msg == MSG_AGENT {
        crate::agent::link::run(lp, |q| STATE.with(|c| c.borrow_mut().as_mut().ok_or("Clock is starting".to_string())?.agent(q)));
        return LRESULT(0);
    }
    let settings_m = STATE.with(|c| c.borrow().as_ref().map_or(0, |s| s.msg_settings));
    if settings_m != 0 && msg == settings_m {
        STATE.with(|c| {
            if let Some(st) = c.borrow_mut().as_mut() {
                st.dark = want_dark();
                st.accent = accent_color();
                apply_frame(h, st.dark, true);
                let _ = InvalidateRect(Some(h), None, false);
            }
        });
        return LRESULT(0);
    }

    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => {
            if wp.0 == 1 {
                // SIZE_MINIMIZED: release backbuffer and compact freed heap blocks.
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.cv = None;
                    }
                });
                if let Ok(heap) = windows::Win32::System::Memory::GetProcessHeap() {
                    let _ = windows::Win32::System::Memory::HeapCompact(
                        heap,
                        windows::Win32::System::Memory::HEAP_FLAGS(0),
                    );
                }
                return LRESULT(0);
            }
            let pw = (lp.0 & 0xFFFF) as u16 as f32;
            let ph = ((lp.0 >> 16) & 0xFFFF) as u16 as f32;
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.w = (pw / st.scale).max(1.0);
                    st.h = (ph / st.scale).max(1.0);
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let dpi = (wp.0 & 0xFFFF) as u32;
            let rc = *(lp.0 as *const RECT);
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.scale = (dpi.max(96) as f32) / 96.0;
                }
            });
            let _ = SetWindowPos(h, None, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOZORDER | SWP_NOACTIVATE);
            return LRESULT(0);
        }
        WM_TIMER => {
            if wp.0 == TIMER_TICK {
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        if st.tick() {
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    }
                });
            }
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.paint(hdc);
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let up = (wp.0 >> 16) as u16 as i16 > 0;
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.top_row = if up { st.top_row.saturating_sub(1) } else { st.top_row + 1 };
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    if !st.tracking {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                        st.tracking = true;
                    }
                    let hit = st.hit_at(px / st.scale, py / st.scale);
                    if hit != st.hover {
                        st.hover = hit;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.tracking = false;
                    if st.hover.is_some() {
                        st.hover = None;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    if let Some(idx) = st.hit_at(px / st.scale, py / st.scale) {
                        match st.hits[idx].1 {
                            Hit::Nav(p) => {
                                st.page = p;
                                st.top_row = 0;
                            }
                            Hit::DismissBanner => st.banner = None,
                            Hit::FocusMinus => {
                                if !st.focus_running {
                                    st.focus_mins = st.focus_mins.saturating_sub(5).max(1);
                                    if !st.focus_is_rest {
                                        st.focus_rem_ms = st.focus_mins * 60_000;
                                    }
                                }
                            }
                            Hit::FocusPlus => {
                                if !st.focus_running {
                                    st.focus_mins = (st.focus_mins + 5).min(999);
                                    if !st.focus_is_rest {
                                        st.focus_rem_ms = st.focus_mins * 60_000;
                                    }
                                }
                            }
                            Hit::FocusEdit => {
                                if !st.focus_running {
                                    let cur = st.focus_mins.to_string();
                                    if let Some(val) = crate::app_frame::prompt_text(st.hwnd, "Focus Duration", "Enter focus minutes (1-999):", &cur) {
                                        if let Ok(m) = val.trim().parse::<u64>() {
                                            st.focus_mins = m.clamp(1, 999);
                                            if !st.focus_is_rest {
                                                st.focus_rem_ms = st.focus_mins * 60_000;
                                            }
                                        }
                                    }
                                }
                            }
                            Hit::RestMinus => {
                                if !st.focus_running {
                                    st.rest_mins = st.rest_mins.saturating_sub(1).max(1);
                                    if st.focus_is_rest {
                                        st.focus_rem_ms = st.rest_mins * 60_000;
                                    }
                                }
                            }
                            Hit::RestPlus => {
                                if !st.focus_running {
                                    st.rest_mins = (st.rest_mins + 1).min(999);
                                    if st.focus_is_rest {
                                        st.focus_rem_ms = st.rest_mins * 60_000;
                                    }
                                }
                            }
                            Hit::RestEdit => {
                                if !st.focus_running {
                                    let cur = st.rest_mins.to_string();
                                    if let Some(val) = crate::app_frame::prompt_text(st.hwnd, "Rest Duration", "Enter rest minutes (1-999):", &cur) {
                                        if let Ok(m) = val.trim().parse::<u64>() {
                                            st.rest_mins = m.clamp(1, 999);
                                            if st.focus_is_rest {
                                                st.focus_rem_ms = st.rest_mins * 60_000;
                                            }
                                        }
                                    }
                                }
                            }
                            Hit::FocusPhaseSwitch => {
                                st.focus_running = false;
                                st.focus_is_rest = !st.focus_is_rest;
                                st.focus_rem_ms = if st.focus_is_rest { st.rest_mins } else { st.focus_mins } * 60_000;
                            }
                            Hit::FocusPreset(f, r) => {
                                st.focus_running = false;
                                st.focus_is_rest = false;
                                st.focus_mins = f;
                                st.rest_mins = r;
                                st.focus_rem_ms = f * 60_000;
                            }
                            Hit::FocusToggle => {
                                if st.focus_running {
                                    st.focus_running = false;
                                } else {
                                    if st.focus_rem_ms == 0 {
                                        st.focus_rem_ms = if st.focus_is_rest { st.rest_mins } else { st.focus_mins } * 60_000;
                                    }
                                    st.focus_running = true;
                                    st.focus_last = Some(now_ms());
                                }
                            }
                            Hit::FocusReset => {
                                st.focus_running = false;
                                st.focus_rem_ms = if st.focus_is_rest { st.rest_mins } else { st.focus_mins } * 60_000;
                            }
                            Hit::TimerAdd(secs) => {
                                let lbl = format!("{} min timer", secs / 60);
                                st.timers.push(TimerItem::new(&lbl, secs));
                            }
                            Hit::TimerToggle(i) => {
                                if let Some(t) = st.timers.get_mut(i) {
                                    if t.running {
                                        t.running = false;
                                    } else {
                                        if t.rem_ms == 0 {
                                            t.rem_ms = t.total_ms;
                                            t.finished = false;
                                        }
                                        t.running = true;
                                        t.last_tick = Some(now_ms());
                                    }
                                }
                            }
                            Hit::TimerReset(i) => {
                                if let Some(t) = st.timers.get_mut(i) {
                                    t.running = false;
                                    t.rem_ms = t.total_ms;
                                    t.finished = false;
                                }
                            }
                            Hit::TimerDelete(i) => {
                                if i < st.timers.len() {
                                    st.timers.remove(i);
                                }
                            }
                            Hit::AlarmAddHour(d) => {
                                st.new_alarm_h = ((st.new_alarm_h as i32 + d).rem_euclid(24)) as u16;
                            }
                            Hit::AlarmAddMin(d) => {
                                st.new_alarm_m = ((st.new_alarm_m as i32 + d).rem_euclid(60)) as u16;
                            }
                            Hit::AlarmCreate => {
                                let n = st.alarms.len() + 1;
                                st.alarms.push(AlarmItem {
                                    hour: st.new_alarm_h,
                                    minute: st.new_alarm_m,
                                    label: format!("Alarm {n}"),
                                    enabled: true,
                                    last_fired: 0,
                                });
                            }
                            Hit::AlarmToggle(i) => {
                                if let Some(a) = st.alarms.get_mut(i) {
                                    a.enabled = !a.enabled;
                                }
                            }
                            Hit::AlarmDelete(i) => {
                                if i < st.alarms.len() {
                                    st.alarms.remove(i);
                                }
                            }
                            Hit::SwToggle => {
                                if st.sw_running {
                                    st.sw_elapsed = st.sw_current();
                                    st.sw_running = false;
                                    st.sw_started = None;
                                } else {
                                    st.sw_running = true;
                                    st.sw_started = Some(now_ms());
                                }
                            }
                            Hit::SwLap => {
                                if st.sw_running {
                                    let total = st.sw_current();
                                    let prev = st.sw_laps.first().map(|x| x.1).unwrap_or_default();
                                    st.sw_laps.insert(0, (total.saturating_sub(prev), total));
                                }
                            }
                            Hit::SwReset => {
                                st.sw_running = false;
                                st.sw_elapsed = Duration::ZERO;
                                st.sw_started = None;
                                st.sw_laps.clear();
                            }
                        }
                        st.sync_island(false);
                        st.sync_timer();
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_CLOSE => {
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.sync_island(true);
                    if st.persist_state {
                        save_clock_state(&st.timers, &st.alarms, st.focus_mins);
                    }
                }
            });
            let _ = KillTimer(Some(h), TIMER_TICK);
            save_window(h, "ClockWindow", None);
            let _ = DestroyWindow(h);
            return LRESULT(0);
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

/// Request from an AI agent or script (crate::agent), handled between messages.
const MSG_AGENT: u32 = WM_APP + 0x61;

/// Saved timers (name, seconds) and alarms (time, label, on), for reading without the app.
pub fn saved() -> (Vec<(String, u64)>, Vec<(String, String, bool)>) {
    let (t, a, _) = load_clock_state().unwrap_or_default();
    (
        t.into_iter().map(|t| (t.name, t.total_ms / 1000)).collect(),
        a.into_iter().map(|a| (format!("{:02}:{:02}", a.hour, a.minute), a.label, a.enabled)).collect(),
    )
}

/// "7:30" or "19:05" as hour and minute.
pub fn parse_time(s: &str) -> Option<(u16, u16)> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m) = (h.parse::<u16>().ok()?, m.parse::<u16>().ok()?);
    (h < 24 && m < 60).then_some((h, m))
}

fn state_file() -> Option<std::path::PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join("AetherRS").join("Clock").join("state.ini"))
}

fn save_clock_state(timers: &[TimerItem], alarms: &[AlarmItem], focus_mins: u64) {
    let Some(p) = state_file() else { return };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut out = format!("F|{focus_mins}\n");
    for t in timers {
        let clean = t.name.replace(['|', '\r', '\n'], " ");
        out.push_str(&format!("T|{}|{}\n", clean, (t.total_ms / 1000).max(1)));
    }
    for a in alarms {
        let clean = a.label.replace(['|', '\r', '\n'], " ");
        out.push_str(&format!("A|{}|{}|{}|{}\n", a.hour, a.minute, a.enabled as u8, clean));
    }
    // A crash halfway must not cost the alarms: write next to the file, then swap.
    let tmp = p.with_extension("tmp");
    if std::fs::write(&tmp, out).is_ok() {
        let _ = std::fs::rename(&tmp, &p);
    }
}

fn load_clock_state() -> Option<(Vec<TimerItem>, Vec<AlarmItem>, u64)> {
    let p = state_file()?;
    let raw = std::fs::read_to_string(p).ok()?;
    let mut timers = Vec::new();
    let mut alarms = Vec::new();
    let mut focus_mins = 25u64;
    for line in raw.lines() {
        let parts: Vec<&str> = line.split('|').collect();
        match parts.as_slice() {
            ["F", m] => {
                if let Ok(v) = m.parse::<u64>() {
                    focus_mins = v.clamp(5, 180);
                }
            }
            ["T", name, secs] => {
                if let Ok(s) = secs.parse::<u64>() {
                    timers.push(TimerItem::new(name, s.max(1)));
                }
            }
            ["A", h, m, en, label] => {
                if let (Ok(hh), Ok(mm)) = (h.parse::<u16>(), m.parse::<u16>()) {
                    alarms.push(AlarmItem {
                        hour: hh % 24,
                        minute: mm % 60,
                        label: (*label).to_string(),
                        enabled: *en == "1",
                        last_fired: 0,
                    });
                }
            }
            _ => {}
        }
    }
    if timers.is_empty() && alarms.is_empty() {
        None
    } else {
        Some((timers, alarms, focus_mins))
    }
}

pub fn run() -> i32 {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(CLASS);

    let no_session = std::env::args().skip(1).any(|a| a.eq_ignore_ascii_case("--no-session"));
    if !no_session {
        if let Ok(prev) = unsafe { FindWindowW(pcw(&cls_w), PCWSTR::null()) } {
            if !prev.0.is_null() {
                unsafe {
                    if IsIconic(prev).as_bool() {
                        let _ = ShowWindow(prev, SW_RESTORE);
                    }
                    let _ = SetForegroundWindow(prev);
                }
                return 0;
            }
        }
    }

    let (big, small) = crate::app_frame::load_app_icons();

    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: inst.into(),
        hIcon: big,
        hIconSm: small,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls_w),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96);
    let scale = dpi as f32 / 96.0;
    let title_w = to_wide_z("Clock");
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (800.0 * scale).round() as i32,
            (540.0 * scale).round() as i32,
            None,
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        return 1;
    };

    let dark = want_dark();
    apply_frame(hwnd, dark, true);
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }

    let mut cr = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut cr); }
    let wdpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;

    let mut start_page = Page::Focus;
    for a in std::env::args().skip(1) {
        if a.eq_ignore_ascii_case("--page=timer") { start_page = Page::Timer; }
        else if a.eq_ignore_ascii_case("--page=alarm") { start_page = Page::Alarm; }
        else if a.eq_ignore_ascii_case("--page=stopwatch") { start_page = Page::Stopwatch; }
        else if a.eq_ignore_ascii_case("--page=world") { start_page = Page::World; }
    }

    let (saved_timers, saved_alarms, saved_focus) = if no_session {
        None
    } else {
        load_clock_state()
    }.unwrap_or_else(|| {
        (
            vec![TimerItem::new("5 min timer", 300), TimerItem::new("15 min timer", 900)],
            vec![
                AlarmItem { hour: 7, minute: 0, label: "Good morning".into(), enabled: false, last_fired: 0 },
                AlarmItem { hour: 9, minute: 0, label: "Standup".into(), enabled: false, last_fired: 0 },
            ],
            25u64,
        )
    });

    let lt0 = unsafe { GetLocalTime() };
    STATE.with(|c| {
        let mut st = Box::new(AppState {
            hwnd,
            dark,
            accent: accent_color(),
            scale: wdpi,
            w: (cr.right as f32 / wdpi).max(1.0),
            h: (cr.bottom as f32 / wdpi).max(1.0),
            page: start_page,
            cv: None,
            fonts: ClockFonts::new(wdpi),
            timer_ms: 0,
            last_min: (lt0.wHour, lt0.wMinute),
            island_active: false,
            island_last_sec: u64::MAX,
            focus_mins: saved_focus,
            rest_mins: 5,
            focus_is_rest: false,
            focus_rem_ms: saved_focus * 60_000,
            focus_running: false,
            focus_last: None,
            alarm_prev_min: None,
            focus_done_today: 0,
            timers: saved_timers,
            alarms: saved_alarms,
            new_alarm_h: 8,
            new_alarm_m: 0,
            sw_elapsed: Duration::ZERO,
            sw_running: false,
            sw_started: None,
            sw_laps: Vec::new(),
            banner: None,
            top_row: 0,
            hover: None,
            hits: Vec::new(),
            tracking: false,
            persist_state: !no_session,
            msg_settings: settings_msg(),
        });
        st.sync_timer();
        *c.borrow_mut() = Some(st);
    });

    if !restore_window(hwnd, "ClockWindow") {
        crate::app_frame::show_first(hwnd);
    }
    let _ = unsafe { SetForegroundWindow(hwnd) };

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
    STATE.with(|c| *c.borrow_mut() = None);
    0
}

#[cfg(test)]
mod tests;
