//! Values that are slow to get, read on a thread and kept: weather, news, drives, pictures.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use crate::widget_logic as wl;
use crate::bar::IT_BIN;
use crate::ids::WM_W12_WIDGET_IPC;
use crate::prelude::*;
use crate::win::MSG;
use super::bar::bar_widget_repaint;
use super::files::{load_bin, load_drives, load_photo, load_recents, photo_folder};
use super::online::{load_news, load_sports, load_stocks, load_weather, online_source, weather_auto, weather_city};
use super::refresh::invalidate_widget_by_id;
use super::shelf::gallery_repaint;

#[derive(Clone, Default, PartialEq)]
pub(super) struct Weather {
    pub(super) city: String,
    pub(super) temp: f64,
    pub(super) code: i64,
    pub(super) day: bool,
    /// (weekday 0 = Sunday, code, low, high)
    pub(super) days: Vec<(i32, i64, f64, f64)>,
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct Drive {
    pub(super) name: String,
    pub(super) free: u64,
    pub(super) total: u64,
}

/// A decoded picture, premultiplied BGRA.
#[derive(Default)]
pub(super) struct Photo {
    pub(super) path: String,
    pub(super) w: u32,
    pub(super) h: u32,
    pub(super) px: Vec<u8>,
    pub(super) serial: u32,
}

#[derive(Clone, PartialEq)]
pub(super) struct Quote {
    pub(super) sym: String,
    pub(super) name: String,
    pub(super) price: f64,
    /// Change since the last close, in percent.
    pub(super) pct: f64,
    pub(super) line: Vec<f32>,
}

#[derive(Clone, PartialEq)]
pub(super) struct Game {
    /// Home, then away: short name and score.
    pub(super) side: [(String, String); 2],
    pub(super) at: i64,
    /// 0 = not started, 1 = playing, 2 = over.
    pub(super) state: u8,
    /// "FT", "63'", "Q3 4:12".
    pub(super) note: String,
}

/// Data of an online widget, kept with the setting it was fetched for.
pub(super) struct Online<T> {
    pub(super) of: String,
    pub(super) list: Vec<T>,
    pub(super) failed: bool,
}

impl<T: PartialEq> Online<T> {
    pub(super) const fn new() -> Self {
        Online { of: String::new(), list: Vec::new(), failed: false }
    }

    /// Take a new result. An empty `new` keeps the old list of the same source. True = repaint.
    pub(super) fn put(&mut self, of: &str, new: Option<Vec<T>>, f: Feed) -> bool {
        let other = self.of != of;
        if other {
            self.of = of.to_string();
            self.list.clear();
        }
        match new {
            Some(l) => {
                let changed = other || self.failed || self.list != l;
                self.list = l;
                self.failed = false;
                changed
            }
            None => {
                FEED_DUE[f as usize].store(tick_now() + 3 * 60_000, Ordering::Relaxed);
                !std::mem::replace(&mut self.failed, true) || other
            }
        }
    }
}

pub(super) struct Extra {
    pub(super) news: Online<wl::Story>,
    pub(super) stocks: Online<Quote>,
    pub(super) sports: Online<Game>,
    pub(super) drives: Vec<Drive>,
    /// Recycle Bin: items and bytes.
    pub(super) bin: Option<(u64, u64)>,
    /// (name shown, shortcut to open)
    pub(super) recents: Vec<(String, String)>,
    pub(super) weather: Option<Weather>,
    pub(super) weather_failed: bool,
    pub(super) photo: Photo,
    pub(super) photo_none: bool,
}

static EXTRA: Mutex<Extra> = Mutex::new(Extra {
    news: Online::new(),
    stocks: Online::new(),
    sports: Online::new(),
    drives: Vec::new(),
    bin: None,
    recents: Vec::new(),
    weather: None,
    weather_failed: false,
    photo: Photo { path: String::new(), w: 0, h: 0, px: Vec::new(), serial: 0 },
    photo_none: false,
});

pub(super) fn extra() -> std::sync::MutexGuard<'static, Extra> {
    EXTRA.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Feed {
    Drives = 0,
    Bin = 1,
    Recents = 2,
    Weather = 3,
    Photo = 4,
    News = 5,
    Stocks = 6,
    Sports = 7,
}

pub(super) const FEEDS: [Feed; 8] =
    [Feed::Drives, Feed::Bin, Feed::Recents, Feed::Weather, Feed::Photo, Feed::News, Feed::Stocks, Feed::Sports];

/// Next refresh (tick ms) and the worker in flight, one bit per feed. `FEED_DIRTY` = results to repaint.
pub(super) static FEED_DUE: [AtomicU64; FEEDS.len()] = [const { AtomicU64::new(0) }; FEEDS.len()];
static FEED_BUSY: AtomicU32 = AtomicU32::new(0);
static FEED_DIRTY: AtomicU32 = AtomicU32::new(0);

pub(super) fn tick_now() -> u64 {
    // SAFETY: no arguments.
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

impl Feed {
    pub(super) fn every_ms(self) -> u64 {
        match self {
            Feed::Drives => 60_000,
            Feed::Bin | Feed::Recents => 30_000,
            Feed::Weather => 30 * 60_000,
            Feed::Photo => 10 * 60_000,
            Feed::News => 15 * 60_000,
            Feed::Stocks => 5 * 60_000,
            // Every two minutes while a game is on, set by `load_sports`.
            Feed::Sports => 20 * 60_000,
        }
    }

    pub(super) fn widget(self) -> &'static str {
        ["storage", "bin", "recent", "weather", "photo", "news", "stocks", "sports"][self as usize]
    }
}

/// Start a refresh when the data is older than its interval. Returns at once.
pub(super) fn feed_want(f: Feed) {
    let now = tick_now();
    if now < FEED_DUE[f as usize].load(Ordering::Relaxed) {
        return;
    }
    let bit = 1u32 << f as u32;
    if FEED_BUSY.fetch_or(bit, Ordering::SeqCst) & bit != 0 {
        return;
    }
    FEED_DUE[f as usize].store(now + f.every_ms(), Ordering::Relaxed);
    let auto = f == Feed::Weather && weather_auto();
    let city = if f == Feed::Weather { weather_city() } else { None };
    let source = match f {
        Feed::Photo => photo_folder(),
        Feed::News | Feed::Stocks | Feed::Sports => online_source(f),
        _ => String::new(),
    };
    let spawned = aether_core::background::aside("widget-data", move || {
        let com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) }.is_ok();
        let changed = match f {
            Feed::Drives => load_drives(),
            Feed::Bin => load_bin(),
            Feed::Recents => load_recents(),
            Feed::Weather => load_weather(auto, city),
            Feed::Photo => load_photo(&source),
            Feed::News => load_news(&source),
            Feed::Stocks => load_stocks(&source),
            Feed::Sports => load_sports(&source),
        };
        if com {
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        }
        FEED_BUSY.fetch_and(!bit, Ordering::SeqCst);
        if changed {
            FEED_DIRTY.fetch_or(bit, Ordering::SeqCst);
            let _ = unsafe { PostMessageW(Some(MSG.get()), WM_W12_WIDGET_IPC, WPARAM(1), LPARAM(0)) };
        }
    });
    if !spawned {
        FEED_BUSY.fetch_and(!bit, Ordering::SeqCst);
    }
}

/// Fetch again as soon as the widget is drawn next.
pub(super) fn feed_refresh(f: Feed) {
    FEED_DUE[f as usize].store(0, Ordering::Relaxed);
    feed_want(f);
}

/// Repaint the widgets whose data arrived (`WM_W12_WIDGET_IPC`).
pub(super) fn feeds_deliver() {
    let dirty = FEED_DIRTY.swap(0, Ordering::SeqCst);
    for f in FEEDS {
        if dirty & (1 << f as u32) != 0 {
            invalidate_widget_by_id(f.widget());
            if f == Feed::Weather {
                invalidate_widget_by_id("clock");
                invalidate_widget_by_id("today");
            }
            if f == Feed::Weather && crate::prefs::BAR_WEATHER.get() {
                bar_widget_repaint(crate::bar::IT_WEATHER);
            }
            if f == Feed::Bin && crate::hooks::bar_live(crate::bar_plan::Part::Bin) {
                bar_widget_repaint(IT_BIN);
            }
        }
    }
    if dirty != 0 {
        gallery_repaint();
    }
}
