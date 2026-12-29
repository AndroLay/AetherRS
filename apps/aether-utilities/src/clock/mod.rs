//! AetherRS Clock (`aetherclock.exe`): focus sessions, timers, alarms, a stopwatch, and the time in other cities.
//!
//! Every time is set the same way (edit.rs). The focus session belongs to the whole desktop (crate::focus), so the notch
//! shows and controls the same one. While a timer or an alarm is on, closing the window only hides it.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use windows::Win32::System::SystemInformation::GetTickCount64;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, HDC, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, restore_window, save_window, settings_msg, want_dark};
use crate::focus::{self, Phase};
use crate::places::{Place, Places};
use crate::tones;
use crate::wide::{pcw, to_wide_z};

pub mod edit;
mod notch;
mod view;
pub mod zones;

const CLASS: &str = "AetherRSClock";
const TIMER_TICK: usize = 1;
/// It rings for so long; the message stays until somebody answers it.
const RING_MS: u64 = 60_000;
/// "5 more minutes".
const MORE_SECS: u32 = 300;
const CITY_BOX: &str = "city";

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let (r, g, b) = crate::app_frame::adaptive_accent(want_dark());
    rgba(r, g, b, 1.0)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    Focus,
    Timer,
    Alarm,
    Stopwatch,
    World,
    Sound,
}

impl Page {
    const ALL: [Page; 6] = [Page::Focus, Page::Timer, Page::Alarm, Page::Stopwatch, Page::World, Page::Sound];

    fn label(self) -> &'static str {
        match self {
            Page::Focus => "Focus",
            Page::Timer => "Timer",
            Page::Alarm => "Alarm",
            Page::Stopwatch => "Stopwatch",
            Page::World => "World clock",
            Page::Sound => "Sound",
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Page::Focus => "\u{E81D}",
            Page::Timer => "\u{E916}",
            Page::Alarm => "\u{EA8F}",
            Page::Stopwatch => "\u{E823}",
            Page::World => "\u{E909}",
            Page::Sound => "\u{E767}",
        }
    }
    fn named(s: &str) -> Option<Page> {
        ["focus", "timer", "alarm", "stopwatch", "world", "sound"].iter().position(|n| s.eq_ignore_ascii_case(n)).map(|i| Page::ALL[i])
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
    // SAFETY: no parameters.
    unsafe { GetTickCount64() }
}

struct TimerItem {
    /// Stays the same while the list changes; buttons in the notch name it.
    id: u32,
    name: String,
    total_ms: u64,
    rem_ms: u64,
    running: bool,
    last_tick: Option<u64>,
    finished: bool,
}

impl TimerItem {
    fn new(name: &str, secs: u64) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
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
    fn start(&mut self) {
        if self.rem_ms == 0 {
            self.rem_ms = self.total_ms;
        }
        (self.running, self.finished, self.last_tick) = (true, false, Some(now_ms()));
    }
    fn toggle(&mut self) {
        if self.running {
            self.tick(now_ms());
            self.running = false;
        } else {
            self.start();
        }
    }
    fn reset(&mut self) {
        (self.running, self.finished, self.rem_ms) = (false, false, self.total_ms);
    }
    /// So much longer; a timer that was over begins again with it.
    fn more(&mut self, secs: u32) {
        self.rem_ms += u64::from(secs) * 1000;
        self.total_ms = self.total_ms.max(self.rem_ms);
        if self.finished {
            (self.running, self.finished, self.last_tick) = (true, false, Some(now_ms()));
        }
    }
}

struct AlarmItem {
    hour: u16,
    minute: u16,
    label: String,
    enabled: bool,
    /// Bit 0 = Monday.
    days: u8,
    /// Year, month and day (YYYYMMDD) of the last firing, so the same day is not repeated.
    last_fired: u32,
}

const EVERY_DAY: u8 = 127;

impl AlarmItem {
    fn new(minute: u32, days: u8, label: String) -> Self {
        Self { hour: (minute / 60 % 24) as u16, minute: (minute % 60) as u16, label, enabled: true, days, last_fired: 0 }
    }
    /// A changed alarm may ring today again.
    fn set(&mut self, secs: u32) {
        (self.hour, self.minute, self.last_fired) = ((secs / 3600) as u16, (secs / 60 % 60) as u16, 0);
    }
    fn secs(&self) -> u32 {
        u32::from(self.hour) * 3600 + u32::from(self.minute) * 60
    }
}

/// Which time a field of cells sets.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Slot {
    NewTimer,
    Timer(usize),
    Part(Phase),
    NewAlarm,
    Alarm(usize),
}

impl Slot {
    fn kind(self) -> edit::Kind {
        match self {
            Slot::NewAlarm | Slot::Alarm(_) => edit::Kind::Clock,
            _ => edit::Kind::Length,
        }
    }
}

/// The cell being typed into. The time is only taken over while it makes sense, so that "05" can begin with a 0.
#[derive(Clone, Copy)]
struct Edit {
    slot: Slot,
    cell: usize,
    first: bool,
    secs: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Nav(Page),
    /// A cell of a field, and its arrows.
    Cell(Slot, usize),
    Step(Slot, i32),
    FocusToggle,
    FocusSkip,
    FocusStop,
    FocusRounds(i32),
    FocusGoesOn,
    TimerNew,
    TimerToggle(usize),
    TimerReset(usize),
    TimerMore(usize),
    TimerDelete(usize),
    TimerName(usize),
    AlarmNew,
    NewDay(u8),
    AlarmToggle(usize),
    AlarmDelete(usize),
    AlarmName(usize),
    AlarmDay(usize, u8),
    SwToggle,
    SwLap,
    SwReset,
    CityAdd(usize),
    CityDelete(usize),
    CityClear,
    Tone(usize),
    ToneFile,
    Volume(i32),
    RingStop,
    RingMore,
}

/// What has to be asked in a window of its own, after the state is free again.
enum Ask {
    TimerName(usize, String),
    AlarmName(usize, String),
    ToneFile,
}

/// What rings.
#[derive(Clone, Copy, PartialEq)]
enum Ringing {
    /// Its number, not its place in the list.
    Timer(u32),
    Alarm,
    Focus,
}

struct ClockFonts {
    scale: f32,
    h1: Font,
    big: Font,
    /// Large cells of a field.
    cell: Font,
    /// Small cells of a field.
    small_cell: Font,
    med: Font,
    body: Font,
    sub: Font,
    /// Small and in the middle.
    ring: Font,
    btn: Font,
    ico: Font,
    chevron: Font,
}

impl ClockFonts {
    fn new(scale: f32) -> Self {
        let (show, text, icons) = ("Segoe UI Variable Display", "Segoe UI Variable Text", "Segoe Fluent Icons");
        Self {
            scale,
            h1: Font::new(show, 22.0, 600, false, scale),
            big: Font::new(show, 42.0, 600, true, scale),
            cell: Font::new(show, 34.0, 600, true, scale),
            small_cell: Font::new(text, 14.0, 600, true, scale),
            med: Font::new(show, 24.0, 600, false, scale),
            body: Font::new(text, 13.0, 500, false, scale),
            sub: Font::new(text, 11.5, 400, false, scale),
            ring: Font::new(text, 11.5, 400, true, scale),
            btn: Font::new(text, 12.5, 600, true, scale),
            ico: Font::new(icons, 14.0, 400, true, scale),
            chevron: Font::new(icons, 8.5, 400, true, scale),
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
    fonts: ClockFonts,
    timer_ms: u32,
    last_min: (u16, u16),
    /// Closed, but something is still counting.
    hidden: bool,
    notch: notch::Link,
    edit: Option<Edit>,
    // Minute of the previous alarm check, to see whether an alarm time was jumped over.
    alarm_prev_min: Option<u32>,
    timers: Vec<TimerItem>,
    new_timer: u32,
    alarms: Vec<AlarmItem>,
    new_alarm: u32,
    new_days: u8,
    sw_elapsed: Duration,
    sw_running: bool,
    sw_started: Option<u64>,
    sw_laps: Vec<(Duration, Duration)>, // (split, total), the latest first
    cities: Vec<Place>,
    find: String,
    found: Vec<Place>,
    /// All places, only while somebody searches.
    places: Option<Places>,
    banner: Option<String>,
    ringing: Option<(Ringing, u64)>,
    /// First row shown in the lists (mouse wheel).
    top_row: usize,
    hover: Option<Hit>,
    cap_hot: Option<aether_ui::caption::CaptionButton>,
    hits: Vec<(Rect, Hit)>,
    tracking: bool,
    persist_state: bool,
    msg_settings: u32,
    msg_focus: u32,
}

thread_local! {
    static STATE: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
}

/// Work with the state, when nobody else does.
fn with<R>(f: impl FnOnce(&mut AppState) -> R) -> Option<R> {
    STATE.with(|c| c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()).map(|s| f(s)))
}

fn fmt_hms(ms: u64) -> String {
    let total_s = ms.div_ceil(1000);
    let (h, m, s) = (total_s / 3600, total_s / 60 % 60, total_s % 60);
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn fmt_sw(d: Duration) -> String {
    let ms = d.as_millis() as u64;
    format!("{:02}:{:02}:{:02}.{:02}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms / 10 % 100)
}

/// Names for timers that got none: "Timer 25 min". Names are kept in the language in which they were made, because
/// those of the user are never translated.
fn timer_name(secs: u32) -> String {
    crate::lang::tr(&format!("Timer {}", focus::show_length(secs))).into_owned()
}

fn alarm_name(n: usize) -> String {
    crate::lang::tr(&format!("Alarm {n}")).into_owned()
}

impl AppState {
    fn sw_current(&self) -> Duration {
        let run = self.sw_started.filter(|_| self.sw_running).map_or(0, |s| now_ms().saturating_sub(s));
        self.sw_elapsed + Duration::from_millis(run)
    }

    fn redraw(&self) {
        // SAFETY: our own window.
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    /// What agents can ask: `list`, `timer` (starts at once) or `alarm`.
    fn agent(&mut self, q: &crate::agent_json::Json) -> Result<crate::agent_json::Json, String> {
        use crate::agent_json::Json;
        let name = q.get("name").str().map(|n| n.trim().chars().take(60).collect::<String>()).filter(|n| !n.is_empty());
        match q.get("cmd").str().unwrap_or("") {
            "list" => {}
            "timer" => {
                let min = q.get("minutes").int().filter(|m| (1..=1440).contains(m)).ok_or("A timer takes 1 to 1440 minutes")? as u64;
                let mut t = TimerItem::new(&name.unwrap_or_else(|| timer_name(min as u32 * 60)), min * 60);
                t.start();
                self.timers.push(t);
                self.page = Page::Timer;
            }
            "alarm" => {
                let (hour, minute) = q.get("time").str().and_then(parse_time).ok_or("Give the time as 07:30 or 19:05")?;
                let label = name.unwrap_or_else(|| alarm_name(self.alarms.len() + 1));
                self.alarms.push(AlarmItem::new(u32::from(hour) * 60 + u32::from(minute), EVERY_DAY, label));
                self.page = Page::Alarm;
            }
            other => return Err(format!("Unknown request '{other}'")),
        }
        self.save();
        self.sync();
        self.redraw();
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

    /// After every change: the notch, and how often to look.
    fn sync(&mut self) {
        self.notch.show(self.hwnd, &self.timers, self.ringing.map(|r| r.0), self.banner.as_deref());
        // SAFETY: no parameters.
        let secs = unsafe { GetLocalTime() }.wSecond;
        let want_ms: u32 = if self.sw_running && self.page == Page::Stopwatch && !self.hidden {
            50
        } else if self.timers.iter().any(|t| t.running) || self.ringing.is_some() || focus::current().running() {
            1000
        } else {
            60u32.saturating_sub(u32::from(secs)).max(1) * 1000
        };
        // The wait for the next minute is set anew each time; the short ones only when they change.
        if want_ms > 1000 || self.timer_ms != want_ms {
            self.timer_ms = want_ms;
            // SAFETY: timer of our own window.
            unsafe { SetTimer(Some(self.hwnd), TIMER_TICK, want_ms, None) };
        }
    }

    fn ring(&mut self, what: Ringing, text: String) {
        self.banner = Some(text);
        self.ringing = Some((what, now_ms()));
        tones::ring(true);
        // SAFETY: our own window.
        unsafe {
            let f = FLASHWINFO { cbSize: size_of::<FLASHWINFO>() as u32, hwnd: self.hwnd, dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG, uCount: 0, dwTimeout: 0 };
            let _ = FlashWindowEx(&f);
            // Without the notch nobody would see why it rings.
            if self.hidden && !focus::notch_is_there() {
                self.hidden = false;
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }
    }

    /// Stop ringing; `more` = five more minutes.
    fn answer(&mut self, more: bool) {
        tones::stop();
        self.banner = None;
        match self.ringing.take() {
            Some((Ringing::Timer(id), _)) => {
                if let Some(t) = self.timers.iter_mut().find(|t| t.id == id) {
                    if more {
                        t.more(MORE_SECS);
                    } else {
                        t.reset();
                    }
                }
            }
            Some((Ringing::Alarm, _)) if more => {
                let mut t = TimerItem::new("Alarm", u64::from(MORE_SECS));
                t.start();
                self.timers.push(t);
            }
            _ => {}
        }
    }

    fn tick(&mut self) -> bool {
        let now = now_ms();
        let mut dirty = false;
        let f = focus::current();
        if f.running() {
            dirty = self.page == Page::Focus;
            // The notch ends the parts. When it is not there, or does nothing, it is our turn.
            let over = matches!(f.run, focus::Run::Until(end) if focus::now_ms() > end + 3000);
            if f.due(focus::now_ms()) && (over || !focus::notch_is_there()) {
                if let Some(f) = focus::finish_if_due() {
                    self.ring(Ringing::Focus, focus::news(&f));
                }
            }
        }
        let mut over = None;
        for t in &mut self.timers {
            if t.running {
                if t.tick(now) {
                    over = Some((t.id, t.name.clone()));
                }
                dirty |= self.page == Page::Timer;
            }
        }
        if let Some((id, name)) = over {
            self.ring(Ringing::Timer(id), format!("Time is up: {name}"));
            dirty = true;
        }
        dirty |= self.sw_running && self.page == Page::Stopwatch;
        // SAFETY: no parameters.
        let lt = unsafe { GetLocalTime() };
        let today_key = lt.wYear as u32 * 10000 + lt.wMonth as u32 * 100 + lt.wDay as u32;
        let now_min = lt.wHour as u32 * 60 + lt.wMinute as u32;
        let prev_min = self.alarm_prev_min.replace(now_min);
        let weekday = (lt.wDayOfWeek + 6) % 7; // Monday = 0
        let mut woke = None;
        for a in &mut self.alarms {
            if a.enabled && a.days >> weekday & 1 == 1 && alarm_due(a.secs() / 60, prev_min, now_min, a.last_fired, today_key) {
                a.last_fired = today_key;
                woke = Some(format!("{:02}:{:02} \u{00B7} {}", a.hour, a.minute, a.label));
            }
        }
        if let Some(s) = woke {
            self.ring(Ringing::Alarm, s);
            dirty = true;
        }
        if self.ringing.is_some_and(|r| now.saturating_sub(r.1) > RING_MS) {
            tones::stop();
        }
        let cur_min = (lt.wHour, lt.wMinute);
        if cur_min != self.last_min {
            self.last_min = cur_min;
            dirty |= self.page == Page::World;
        }
        self.sync();
        dirty
    }

    /// Something still counts, so the program has to stay.
    fn busy(&self) -> bool {
        self.ringing.is_some() || self.timers.iter().any(|t| t.running) || self.alarms.iter().any(|a| a.enabled) || self.sw_running || (focus::current().running() && !focus::notch_is_there())
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits.iter().rev().find(|(r, _)| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom).map(|h| h.1)
    }

    // ---- times

    fn time_of(&self, s: Slot) -> u32 {
        if let Some(e) = self.edit.filter(|e| e.slot == s) {
            return e.secs;
        }
        match s {
            Slot::NewTimer => self.new_timer,
            Slot::Timer(i) => self.timers.get(i).map_or(0, |t| t.rem_ms.div_ceil(1000) as u32),
            Slot::Part(p) => focus::current().length(p),
            Slot::NewAlarm => self.new_alarm,
            Slot::Alarm(i) => self.alarms.get(i).map_or(0, AlarmItem::secs),
        }
    }

    fn set_time(&mut self, s: Slot, secs: u32) {
        if s.kind() == edit::Kind::Length && secs == 0 {
            return;
        }
        match s {
            Slot::NewTimer => self.new_timer = secs,
            Slot::Timer(i) => {
                if let Some(t) = self.timers.get_mut(i).filter(|t| !t.running) {
                    // A name that only says the length follows it.
                    if t.name == timer_name((t.total_ms / 1000) as u32) {
                        t.name = timer_name(secs);
                    }
                    t.total_ms = u64::from(secs) * 1000;
                    t.reset();
                }
            }
            Slot::Part(p) => drop(focus::change(|f| f.set_length(p, secs))),
            Slot::NewAlarm => self.new_alarm = secs,
            Slot::Alarm(i) => {
                if let Some(a) = self.alarms.get_mut(i) {
                    a.set(secs);
                }
            }
        }
    }

    fn choose_cell(&mut self, slot: Slot, cell: usize) {
        self.edit = None;
        self.edit = Some(Edit { slot, cell, first: true, secs: self.time_of(slot) });
    }

    /// Count in the chosen cell of this field, or in the minutes.
    fn step(&mut self, slot: Slot, cell: Option<usize>, by: i32) {
        let cell = cell.or(self.edit.filter(|e| e.slot == slot).map(|e| e.cell)).unwrap_or(1);
        let secs = edit::stepped(slot.kind(), self.time_of(slot), cell, by);
        self.edit = Some(Edit { slot, cell, first: true, secs });
        self.set_time(slot, secs);
    }

    fn digit(&mut self, d: u32) -> bool {
        if self.edit.is_none() && self.page == Page::Timer {
            self.choose_cell(Slot::NewTimer, 1);
        }
        let Some(mut e) = self.edit else { return false };
        let (secs, full) = edit::typed(e.slot.kind(), e.secs, e.cell, d, e.first);
        (e.secs, e.first) = (secs, false);
        if full {
            e.first = true;
            e.cell = (e.cell + 1).min(e.slot.kind().cells() - 1);
        }
        self.edit = Some(e);
        self.set_time(e.slot, secs);
        true
    }

    // ---- cities

    fn search_cities(&mut self) {
        self.found.clear();
        self.top_row = 0;
        if self.find.trim().is_empty() {
            self.places = None;
            return;
        }
        if self.places.is_none() {
            self.places = Places::load();
        }
        if let Some(p) = &self.places {
            self.found = p.search(&self.find, &crate::places::country(), 40);
        }
    }

    fn add_city(&mut self, i: usize) {
        if let Some(p) = self.found.get(i).cloned() {
            if !self.cities.iter().any(|c| c.name == p.name && c.region == p.region) {
                self.cities.push(p);
            }
            self.find.clear();
            self.search_cities();
        }
    }

    // ---- clicks and keys

    fn start_new_timer(&mut self) {
        let mut t = TimerItem::new(&timer_name(self.new_timer), u64::from(self.new_timer));
        t.start();
        self.timers.insert(0, t);
        (self.edit, self.top_row) = (None, 0);
    }

    fn add_alarm(&mut self) {
        let n = self.alarms.len() + 1;
        self.alarms.push(AlarmItem::new(self.new_alarm / 60, if self.new_days == 0 { EVERY_DAY } else { self.new_days }, alarm_name(n)));
        self.edit = None;
    }

    fn sw_toggle(&mut self) {
        if self.sw_running {
            self.sw_elapsed = self.sw_current();
            (self.sw_running, self.sw_started) = (false, None);
        } else {
            (self.sw_running, self.sw_started) = (true, Some(now_ms()));
        }
    }

    fn sw_lap(&mut self) {
        if self.sw_running {
            let total = self.sw_current();
            let prev = self.sw_laps.first().map(|x| x.1).unwrap_or_default();
            self.sw_laps.insert(0, (total.saturating_sub(prev), total));
        }
    }

    fn click(&mut self, hit: Option<Hit>) -> Option<Ask> {
        if !matches!(hit, Some(Hit::Cell(..) | Hit::Step(..) | Hit::TimerNew | Hit::AlarmNew)) {
            self.edit = None;
        }
        match hit? {
            Hit::Nav(p) => (self.page, self.top_row) = (p, 0),
            Hit::Cell(s, c) => self.choose_cell(s, c),
            Hit::Step(s, by) => self.step(s, None, by),
            Hit::FocusToggle => drop(focus::change(|f| f.toggle(focus::now_ms()))),
            Hit::FocusSkip => drop(focus::change(|f| f.skip(focus::now_ms()))),
            Hit::FocusStop => drop(focus::change(|f| f.stop())),
            Hit::FocusRounds(by) => drop(focus::change(|f| {
                f.rounds = f.rounds.saturating_add_signed(by).clamp(1, 12);
                f.round = f.round.min(f.rounds);
            })),
            Hit::FocusGoesOn => drop(focus::change(|f| f.goes_on = !f.goes_on)),
            Hit::TimerNew => self.start_new_timer(),
            Hit::TimerToggle(i) => self.timers.get_mut(i)?.toggle(),
            Hit::TimerReset(i) => self.timers.get_mut(i)?.reset(),
            Hit::TimerMore(i) => self.timers.get_mut(i)?.more(60),
            Hit::TimerDelete(i) if i < self.timers.len() => {
                let id = self.timers[i].id;
                if self.ringing.is_some_and(|r| r.0 == Ringing::Timer(id)) {
                    self.answer(false);
                }
                self.timers.remove(i);
            }
            Hit::TimerDelete(_) => {}
            Hit::TimerName(i) => return Some(Ask::TimerName(i, self.timers.get(i)?.name.clone())),
            Hit::AlarmNew => self.add_alarm(),
            Hit::NewDay(d) => self.new_days ^= 1 << d,
            Hit::AlarmToggle(i) => {
                let a = self.alarms.get_mut(i)?;
                a.enabled = !a.enabled;
            }
            Hit::AlarmDelete(i) if i < self.alarms.len() => drop(self.alarms.remove(i)),
            Hit::AlarmDelete(_) => {}
            Hit::AlarmName(i) => return Some(Ask::AlarmName(i, self.alarms.get(i)?.label.clone())),
            Hit::AlarmDay(i, d) => {
                let a = self.alarms.get_mut(i)?;
                a.days ^= 1 << d;
                // An alarm without a day is one that is off.
                if a.days == 0 {
                    (a.days, a.enabled) = (1 << d, false);
                }
            }
            Hit::SwToggle => self.sw_toggle(),
            Hit::SwLap => self.sw_lap(),
            Hit::SwReset => {
                (self.sw_running, self.sw_elapsed, self.sw_started) = (false, Duration::ZERO, None);
                self.sw_laps.clear();
            }
            Hit::CityAdd(i) => self.add_city(i),
            Hit::CityDelete(i) if i < self.cities.len() => drop(self.cities.remove(i)),
            Hit::CityDelete(_) => {}
            Hit::CityClear => {
                self.find.clear();
                self.search_cities();
            }
            Hit::Tone(i) => {
                tones::choose(tones::TONES.get(i)?.0);
                tones::ring(false);
            }
            Hit::ToneFile => return Some(Ask::ToneFile),
            Hit::Volume(by) => {
                tones::set_volume(tones::volume().saturating_add_signed(by * 10));
                tones::ring(false);
            }
            Hit::RingStop => self.answer(false),
            Hit::RingMore => self.answer(true),
        }
        None
    }

    /// True = the key was for us.
    fn key(&mut self, vk: VIRTUAL_KEY) -> bool {
        if let Some(mut e) = self.edit {
            let last = e.slot.kind().cells() - 1;
            let go = |s: &mut Self, cell: usize| s.edit = Some(Edit { cell, first: true, ..e });
            match vk {
                VK_LEFT => go(self, e.cell.saturating_sub(1)),
                VK_RIGHT => go(self, (e.cell + 1).min(last)),
                // SAFETY: reads this thread's keyboard state.
                VK_TAB if unsafe { GetKeyState(VK_SHIFT.0.into()) } < 0 => go(self, if e.cell == 0 { last } else { e.cell - 1 }),
                VK_TAB => go(self, if e.cell == last { 0 } else { e.cell + 1 }),
                VK_UP => self.step(e.slot, None, 1),
                VK_DOWN => self.step(e.slot, None, -1),
                VK_BACK => {
                    (e.secs, e.first) = (edit::erased(e.secs, e.cell), false);
                    self.edit = Some(e);
                    self.set_time(e.slot, e.secs);
                }
                VK_RETURN if e.slot == Slot::NewTimer => self.start_new_timer(),
                VK_RETURN if e.slot == Slot::NewAlarm => self.add_alarm(),
                VK_RETURN | VK_ESCAPE => self.edit = None,
                _ => return false,
            }
            return true;
        }
        match (self.page, vk) {
            (_, VK_ESCAPE | VK_RETURN) if self.ringing.is_some() => self.answer(false),
            (Page::World, VK_RETURN) => self.add_city(0),
            (Page::World, VK_ESCAPE) => {
                self.find.clear();
                self.search_cities();
            }
            (Page::World, _) => {
                let old = self.find.clone();
                if !crate::text_edit::key(CITY_BOX, &mut self.find, vk.0, 60) {
                    return false;
                }
                if self.find != old {
                    self.search_cities();
                }
            }
            (Page::Focus, VK_SPACE) => drop(focus::change(|f| f.toggle(focus::now_ms()))),
            (Page::Stopwatch, VK_SPACE) => self.sw_toggle(),
            (Page::Stopwatch, VK_L) => self.sw_lap(),
            _ => return false,
        }
        true
    }

    fn typed(&mut self, unit: u16) -> bool {
        if self.page == Page::World {
            let new = crate::text_edit::typed(CITY_BOX, &mut self.find, unit, 60);
            if new {
                self.search_cities();
            }
            return new;
        }
        match char::from_u32(u32::from(unit)).and_then(|c| c.to_digit(10)) {
            Some(d) => self.digit(d),
            None => false,
        }
    }

    fn save(&self) {
        if self.persist_state {
            save_clock_state(&self.timers, &self.alarms, &self.cities);
        }
    }
}

/// Everything that has to be asked in a window of its own.
fn ask(h: HWND, a: Ask) {
    use crate::app_frame::prompt_text;
    let clean = |s: String| Some(s.trim().chars().take(60).collect::<String>()).filter(|s| !s.is_empty());
    match a {
        Ask::TimerName(i, now) => {
            if let Some(n) = prompt_text(h, "Timer", "Name:", &now).and_then(clean) {
                with(|s| s.timers.get_mut(i).map(|t| t.name = n));
            }
        }
        Ask::AlarmName(i, now) => {
            if let Some(n) = prompt_text(h, "Alarm", "Name:", &now).and_then(clean) {
                with(|s| s.alarms.get_mut(i).map(|a| a.label = n));
            }
        }
        Ask::ToneFile => {
            if let Some(f) = pick_wav(h) {
                tones::choose(&f);
                tones::ring(false);
            }
        }
    }
    with(|s| {
        s.save();
        s.redraw();
    });
}

fn pick_wav(h: HWND) -> Option<String> {
    use windows::core::w;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{Common::COMDLG_FILTERSPEC, FileOpenDialog, IFileOpenDialog, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, SIGDN_FILESYSPATH};
    // SAFETY: COM on this thread; the text Windows gives is freed.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("WAV"), pszSpec: w!("*.wav") }]).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM).ok()?;
        d.Show(Some(h)).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_GETMINMAXINFO {
        crate::app_frame::keep_min_size(h, lp, 460.0, 400.0);
        return LRESULT(0);
    }
    // Windows can send a message while an earlier one is still using the state (a resize that repaints a
    // child, for example). It gets the default handling instead of ending the app.
    if STATE.with(|c| c.try_borrow().is_err()) {
        return crate::app_frame::busy_message(h, msg, wp, lp);
    }
    if msg == WM_COPYDATA && crate::agent_link::take(h, wp, lp, MSG_AGENT) {
        return LRESULT(1);
    }
    if msg == MSG_AGENT {
        crate::agent_link::run(h, lp, |q| with(|s| s.agent(q)).unwrap_or_else(|| Err("Clock is starting".to_string())));
        return LRESULT(0);
    }
    let (settings_m, focus_m) = with(|s| (s.msg_settings, s.msg_focus)).unwrap_or_default();
    if settings_m != 0 && msg == settings_m {
        with(|st| {
            st.dark = want_dark();
            st.accent = accent_color();
            apply_frame(h, st.dark, true);
            st.redraw();
        });
        return LRESULT(0);
    }
    if focus_m != 0 && msg == focus_m {
        focus::forget();
        with(|st| {
            st.sync();
            st.redraw();
        });
        return LRESULT(0);
    }
    let at = || (((lp.0 & 0xFFFF) as i16) as f32, (((lp.0 >> 16) & 0xFFFF) as i16) as f32);

    match msg {
        WM_NCCALCSIZE | WM_NCHITTEST | WM_NCMOUSEMOVE | 0x02A2 | WM_NCLBUTTONDOWN => {
            let mut handled = None;
            with(|st| {
                handled = crate::chrome::handle_nc_msg(
                    h,
                    msg,
                    wp,
                    lp,
                    st.scale,
                    st.w,
                    st.h,
                    0.0,
                    st.w - crate::chrome::STRIP_W,
                    &mut st.cap_hot,
                );
            });
            if handled.is_none() && msg == WM_NCCALCSIZE {
                handled = Some(crate::chrome::nc_calc_size(h, wp, lp));
            }
            if let Some(res) = handled {
                return res;
            }
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => {
            if wp.0 as u32 == SIZE_MINIMIZED {
                Canvas::release_cached_and_trim();
                crate::log::trim_heaps();
                return LRESULT(0);
            }
            let (w, ht) = ((lp.0 & 0xFFFF) as u16 as f32, ((lp.0 >> 16) & 0xFFFF) as u16 as f32);
            with(|st| {
                (st.w, st.h) = ((w / st.scale).max(1.0), (ht / st.scale).max(1.0));
                st.redraw();
            });
            return LRESULT(0);
        }
        WM_SHOWWINDOW if wp.0 != 0 => {
            with(|st| st.hidden = false);
        }
        WM_DPICHANGED => {
            let dpi = (wp.0 & 0xFFFF) as u32;
            let rc = *(lp.0 as *const RECT);
            with(|st| st.scale = (dpi.max(96) as f32) / 96.0);
            let _ = SetWindowPos(h, None, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOZORDER | SWP_NOACTIVATE);
            return LRESULT(0);
        }
        WM_TIMER => {
            if wp.0 == TIMER_TICK {
                let done = with(|st| {
                    if st.tick() {
                        st.redraw();
                    }
                    st.hidden && !st.busy()
                });
                // Closed long ago, and now nothing counts any more.
                if done == Some(true) {
                    let _ = DestroyWindow(h);
                }
            }
            return LRESULT(0);
        }
        notch::MSG => {
            with(|st| {
                let (id, what) = (lp.0 as u32, wp.0);
                match what {
                    notch::STOP if st.ringing.is_some() => st.answer(false),
                    notch::MORE if st.ringing.is_some() => st.answer(true),
                    _ => {
                        if let Some(t) = st.timers.iter_mut().find(|t| t.id == id) {
                            match what {
                                notch::TOGGLE => t.toggle(),
                                notch::MORE => t.more(60),
                                _ => t.reset(),
                            }
                        }
                    }
                }
                st.sync();
                st.redraw();
            });
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            with(|st| st.paint(hdc));
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let by = if (wp.0 >> 16) as u16 as i16 > 0 { 1 } else { -1 };
            with(|st| {
                match st.hover {
                    Some(Hit::Cell(s, c)) => st.step(s, Some(c), by),
                    Some(Hit::Step(s, _)) => st.step(s, None, by),
                    _ => st.top_row = st.top_row.saturating_add_signed(-(by as isize)),
                }
                st.redraw();
            });
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = at();
            with(|st| {
                if !st.tracking {
                    let mut tme = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                    let _ = TrackMouseEvent(&mut tme);
                    st.tracking = true;
                }
                let (dx, dy) = (px / st.scale, py / st.scale);
                let cap_changed = crate::chrome::update_client_caption_hover(dx, dy, st.w, &mut st.cap_hot);
                let hit = st.hit_at(dx, dy);
                if hit != st.hover || cap_changed {
                    st.hover = hit;
                    st.redraw();
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with(|st| {
                st.tracking = false;
                let had_cap = st.cap_hot.take().is_some();
                if st.hover.take().is_some() || had_cap {
                    st.redraw();
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = at();
            let cap_consumed = with(|st| {
                crate::chrome::handle_client_caption_click(h, px / st.scale, py / st.scale, st.w)
            })
            .unwrap_or(false);
            if cap_consumed {
                return LRESULT(0);
            }
            let q = with(|st| {
                let hit = st.hit_at(px / st.scale, py / st.scale);
                let q = st.click(hit);
                st.save();
                st.sync();
                st.redraw();
                q
            });
            if let Some(q) = q.flatten() {
                ask(h, q);
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let used = with(|st| {
                let used = st.key(VIRTUAL_KEY(wp.0 as u16));
                if used {
                    st.save();
                    st.sync();
                    st.redraw();
                }
                used
            });
            if used == Some(true) {
                return LRESULT(0);
            }
        }
        WM_CHAR => {
            with(|st| {
                if st.typed(wp.0 as u16) {
                    st.redraw();
                }
            });
            return LRESULT(0);
        }
        WM_CLOSE => {
            save_window(h, "ClockWindow", None);
            let stay = with(|st| {
                st.save();
                st.edit = None;
                st.hidden = st.busy();
                st.hidden
            });
            if stay == Some(true) {
                let _ = ShowWindow(h, SW_HIDE);
                Canvas::release_cached_and_trim();
            } else {
                let _ = DestroyWindow(h);
            }
            return LRESULT(0);
        }
        WM_ENDSESSION if wp.0 != 0 => {
            with(|st| st.save());
            return LRESULT(0);
        }
        WM_DESTROY => {
            tones::stop();
            let _ = KillTimer(Some(h), TIMER_TICK);
            with(|st| st.notch.clear());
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

/// Alarms need this program. When one is on, start it out of sight a while after signing in. Called by the desktop.
pub fn wake_for_alarms() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = std::thread::Builder::new().name("alarms".into()).spawn(|| {
            std::thread::sleep(Duration::from_secs(20));
            let exe = crate::log::exe_dir().join("aetherclock.exe");
            if saved().1.iter().any(|a| a.2) && exe.is_file() {
                let _ = std::process::Command::new(exe).arg("--hidden").spawn();
            }
        });
    });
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

type Saved = (Vec<TimerItem>, Vec<AlarmItem>, Vec<Place>);

fn state_text(timers: &[TimerItem], alarms: &[AlarmItem], cities: &[Place]) -> String {
    let clean = |s: &str| s.replace(['|', '\r', '\n'], " ");
    let mut out = String::from("V|2\n");
    for t in timers {
        out.push_str(&format!("T|{}|{}\n", clean(&t.name), (t.total_ms / 1000).max(1)));
    }
    for a in alarms {
        out.push_str(&format!("A|{}|{}|{}|{}|{}\n", a.hour, a.minute, a.enabled as u8, clean(&a.label), a.days));
    }
    for c in cities {
        out.push_str(&format!("W|{}\n", c.to_setting().replace(['\r', '\n'], " ")));
    }
    out
}

/// None = nothing readable. Files of earlier versions have no cities and no days.
fn read_state(raw: &str) -> Option<Saved> {
    let (mut timers, mut alarms, mut cities) = (Vec::new(), Vec::new(), Vec::new());
    let mut known = false;
    for line in raw.lines() {
        known |= line == "V|2";
        if let Some(c) = line.strip_prefix("W|") {
            cities.extend(Place::from_setting(c));
            continue;
        }
        let parts: Vec<&str> = line.split('|').collect();
        match parts.as_slice() {
            ["T", name, secs] => {
                if let Ok(s) = secs.parse::<u64>() {
                    timers.push(TimerItem::new(name, s.clamp(1, 99 * 3600 + 3599)));
                }
            }
            ["A", h, m, en, label, rest @ ..] => {
                if let (Ok(h), Ok(m)) = (h.parse::<u32>(), m.parse::<u32>()) {
                    let days = rest.first().and_then(|d| d.parse::<u8>().ok()).map_or(EVERY_DAY, |d| d & EVERY_DAY);
                    let mut a = AlarmItem::new(h % 24 * 60 + m % 60, if days == 0 { EVERY_DAY } else { days }, (*label).to_string());
                    a.enabled = *en == "1";
                    alarms.push(a);
                }
            }
            _ => {}
        }
    }
    if !known {
        cities = first_cities();
    }
    (known || !timers.is_empty() || !alarms.is_empty()).then_some((timers, alarms, cities))
}

fn first_cities() -> Vec<Place> {
    [
        ("London", "England, United Kingdom", "GMT Standard Time", 51.51, -0.13),
        ("New York", "New York, United States", "Eastern Standard Time", 40.71, -74.01),
        ("Tokyo", "Tokyo, Japan", "Tokyo Standard Time", 35.69, 139.69),
        ("Sydney", "New South Wales, Australia", "AUS Eastern Standard Time", -33.87, 151.21),
    ]
    .map(|(name, region, zone, lat, lon)| Place { name: name.into(), region: region.into(), zone: zone.into(), lat, lon })
    .to_vec()
}

fn first_state() -> Saved {
    let timers = [300, 900].map(|s| TimerItem::new(&timer_name(s), u64::from(s)));
    let mut a = AlarmItem::new(7 * 60, EVERY_DAY, crate::lang::tr("Good morning").into_owned());
    a.enabled = false;
    (timers.into(), vec![a], first_cities())
}

fn save_clock_state(timers: &[TimerItem], alarms: &[AlarmItem], cities: &[Place]) {
    let Some(p) = state_file() else { return };
    let out = state_text(timers, alarms, cities);
    if std::fs::read_to_string(&p).is_ok_and(|old| old == out) {
        return;
    }
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // A crash halfway must not cost the alarms: write next to the file, then swap.
    let tmp = p.with_extension("tmp");
    if std::fs::write(&tmp, out).is_ok() {
        let _ = std::fs::rename(&tmp, &p);
    }
}

fn load_clock_state() -> Option<Saved> {
    read_state(&std::fs::read_to_string(state_file()?).ok()?)
}

fn new_state(hwnd: HWND, saved: Saved, scale: f32, size: (f32, f32)) -> Box<AppState> {
    // SAFETY: no parameters.
    let lt = unsafe { GetLocalTime() };
    let (timers, alarms, cities) = saved;
    Box::new(AppState {
        hwnd,
        dark: want_dark(),
        accent: accent_color(),
        scale,
        w: size.0,
        h: size.1,
        page: Page::Focus,
        fonts: ClockFonts::new(scale),
        timer_ms: 0,
        last_min: (lt.wHour, lt.wMinute),
        hidden: false,
        notch: notch::Link::default(),
        edit: None,
        alarm_prev_min: None,
        timers,
        new_timer: 10 * 60,
        alarms,
        new_alarm: 7 * 3600,
        new_days: EVERY_DAY,
        sw_elapsed: Duration::ZERO,
        sw_running: false,
        sw_started: None,
        sw_laps: Vec::new(),
        cities,
        find: String::new(),
        found: Vec::new(),
        places: None,
        banner: None,
        ringing: None,
        top_row: 0,
        hover: None,
        cap_hot: None,
        hits: Vec::new(),
        tracking: false,
        persist_state: false,
        msg_settings: settings_msg(),
        msg_focus: focus::changed_msg(),
    })
}

pub fn run() -> i32 {
    // SAFETY: a process-wide setting before any window.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    #[cfg(debug_assertions)]
    if let Some(d) = std::env::args().skip_while(|a| a != "--preview").nth(1) {
        view::preview(&d);
        return 0;
    }
    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(CLASS);

    let quiet = std::env::args().skip(1).any(|a| a.eq_ignore_ascii_case("--hidden"));
    let no_session = std::env::args().skip(1).any(|a| a.eq_ignore_ascii_case("--no-session"));
    if !no_session {
        if let Ok(prev) = unsafe { FindWindowW(pcw(&cls_w), PCWSTR::null()) } {
            if !prev.0.is_null() {
                if quiet {
                    return 0;
                }
                // SAFETY: a window of our own class. It may be hidden while a timer runs.
                unsafe {
                    if !IsWindowVisible(prev).as_bool() {
                        let _ = restore_window(prev, "ClockWindow");
                    }
                    let _ = ShowWindow(prev, if IsIconic(prev).as_bool() { SW_RESTORE } else { SW_SHOW });
                    let _ = SetForegroundWindow(prev);
                }
                return 0;
            }
        }
    }

    let (big, small) = crate::app_frame::load_app_icons();

    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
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
    let title_w = to_wide_z(&crate::lang::tr("Clock"));
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (820.0 * scale).round() as i32,
            (560.0 * scale).round() as i32,
            None,
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        return 1;
    };

    apply_frame(hwnd, want_dark(), true);
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        crate::chrome::apply_borderless_frame(hwnd);
    }

    let mut cr = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut cr); }
    let wdpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;
    let saved = if no_session { None } else { load_clock_state() }.unwrap_or_else(first_state);
    let mut st = new_state(hwnd, saved, wdpi, ((cr.right as f32 / wdpi).max(1.0), (cr.bottom as f32 / wdpi).max(1.0)));
    st.persist_state = !no_session;
    if let Some(p) = std::env::args().skip(1).find_map(|a| Page::named(a.strip_prefix("--page=")?)) {
        st.page = p;
    }
    st.sync();
    st.hidden = quiet;
    let nothing = quiet && !st.busy();
    STATE.with(|c| *c.borrow_mut() = Some(st));

    if nothing {
        // SAFETY: our own window; the loop below ends at once.
        let _ = unsafe { DestroyWindow(hwnd) };
    } else if !quiet {
        crate::app_frame::follow_title(hwnd, "Clock");
        crate::guide::on(hwnd, "clock");
        if !restore_window(hwnd, "ClockWindow") {
            crate::app_frame::show_first(hwnd);
        }
        let _ = unsafe { SetForegroundWindow(hwnd) };
    }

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
