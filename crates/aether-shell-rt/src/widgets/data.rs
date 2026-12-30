// ============================================================================
// Data for the extra widgets. Anything that touches a disk or the network runs on a short-lived worker thread;
// the UI thread only reads `EXTRA`. A worker posts one message when its result differs from what is shown.
// ============================================================================

use aether_core::few::SortFew;
use crate::widget_logic as wl;
use std::sync::atomic::{AtomicU32, AtomicU64};

#[derive(Clone, Default, PartialEq)]
pub(crate) struct Weather {
    city: String,
    temp: f64,
    code: i64,
    day: bool,
    /// (weekday 0 = Sunday, code, low, high)
    days: Vec<(i32, i64, f64, f64)>,
}

#[derive(Clone, Default, PartialEq)]
struct Drive {
    name: String,
    free: u64,
    total: u64,
}

/// A decoded picture, premultiplied BGRA.
#[derive(Default)]
struct Photo {
    path: String,
    w: u32,
    h: u32,
    px: Vec<u8>,
    serial: u32,
}

#[derive(Clone, PartialEq)]
struct Quote {
    sym: String,
    name: String,
    price: f64,
    /// Change since the last close, in percent.
    pct: f64,
    line: Vec<f32>,
}

#[derive(Clone, PartialEq)]
struct Game {
    /// Home, then away: short name and score.
    side: [(String, String); 2],
    at: i64,
    /// 0 = not started, 1 = playing, 2 = over.
    state: u8,
    /// "FT", "63'", "Q3 4:12".
    note: String,
}

/// Data of an online widget, kept with the setting it was fetched for.
struct Online<T> {
    of: String,
    list: Vec<T>,
    failed: bool,
}

impl<T: PartialEq> Online<T> {
    const fn new() -> Self {
        Online { of: String::new(), list: Vec::new(), failed: false }
    }

    /// Take a new result. An empty `new` keeps the old list of the same source. True = repaint.
    fn put(&mut self, of: &str, new: Option<Vec<T>>, f: Feed) -> bool {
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

struct Extra {
    news: Online<wl::Story>,
    stocks: Online<Quote>,
    sports: Online<Game>,
    drives: Vec<Drive>,
    /// Recycle Bin: items and bytes.
    bin: Option<(u64, u64)>,
    /// (name shown, shortcut to open)
    recents: Vec<(String, String)>,
    weather: Option<Weather>,
    weather_failed: bool,
    photo: Photo,
    photo_none: bool,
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

fn extra() -> std::sync::MutexGuard<'static, Extra> {
    EXTRA.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Feed {
    Drives = 0,
    Bin = 1,
    Recents = 2,
    Weather = 3,
    Photo = 4,
    News = 5,
    Stocks = 6,
    Sports = 7,
}

const FEEDS: [Feed; 8] =
    [Feed::Drives, Feed::Bin, Feed::Recents, Feed::Weather, Feed::Photo, Feed::News, Feed::Stocks, Feed::Sports];

/// Next refresh (tick ms) and the worker in flight, one bit per feed. `FEED_DIRTY` = results to repaint.
static FEED_DUE: [AtomicU64; FEEDS.len()] = [const { AtomicU64::new(0) }; FEEDS.len()];
static FEED_BUSY: AtomicU32 = AtomicU32::new(0);
static FEED_DIRTY: AtomicU32 = AtomicU32::new(0);

fn tick_now() -> u64 {
    // SAFETY: no arguments.
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

impl Feed {
    fn every_ms(self) -> u64 {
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

    fn widget(self) -> &'static str {
        ["storage", "bin", "recent", "weather", "photo", "news", "stocks", "sports"][self as usize]
    }
}

/// Start a refresh when the data is older than its interval. Returns at once.
pub(crate) fn feed_want(f: Feed) {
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
    let spawned = std::thread::Builder::new().name("widget-data".into()).stack_size(512 * 1024).spawn(move || {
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
    if spawned.is_err() {
        FEED_BUSY.fetch_and(!bit, Ordering::SeqCst);
    }
}

/// Fetch again as soon as the widget is drawn next.
fn feed_refresh(f: Feed) {
    FEED_DUE[f as usize].store(0, Ordering::Relaxed);
    feed_want(f);
}

/// Repaint the widgets whose data arrived (`WM_W12_WIDGET_IPC`).
fn feeds_deliver() {
    let dirty = FEED_DIRTY.swap(0, Ordering::SeqCst);
    for f in FEEDS {
        if dirty & (1 << f as u32) != 0 {
            invalidate_widget_by_id(f.widget());
            if f == Feed::Weather && super::state::BAR_WEATHER.get() {
                bar_widget_repaint(super::state::IT_WEATHER);
            }
            if f == Feed::Bin && super::hooks::bar_live(crate::bar_plan::Part::Bin) {
                bar_widget_repaint(IT_BIN);
            }
        }
    }
    if dirty != 0 {
        gallery_repaint();
    }
}

fn load_drives() -> bool {
    use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
    const FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let root = format!("{}:\\", (b'A' + i as u8) as char);
        let w = to_wide_z(&root);
        if unsafe { GetDriveTypeW(pcw(&w)) } != FIXED {
            continue; // network and card drives can hang or be empty
        }
        let (mut free, mut total) = (0u64, 0u64);
        if unsafe { GetDiskFreeSpaceExW(pcw(&w), Some(&mut free), Some(&mut total), None) }.is_ok() && total > 0 {
            out.push(Drive { name: root[..2].to_string(), free, total });
        }
    }
    let mut e = extra();
    // Free space moves all the time: only a change you could see counts.
    let same = e.drives.len() == out.len()
        && e.drives.iter().zip(&out).all(|(a, b)| a.name == b.name && a.total == b.total && wl::size_text(a.free) == wl::size_text(b.free));
    e.drives = out;
    !same
}

fn load_bin() -> bool {
    use windows::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
    let mut q = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    let got = unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut q) }.is_ok();
    let new = got.then_some((q.i64NumItems.max(0) as u64, q.i64Size.max(0) as u64));
    let mut e = extra();
    let changed = e.bin != new;
    e.bin = new;
    changed
}

fn load_recents() -> bool {
    let mut list: Vec<(std::time::SystemTime, String, String)> = Vec::new();
    if let Ok(ad) = std::env::var("APPDATA") {
        if let Ok(rd) = std::fs::read_dir(format!("{ad}\\Microsoft\\Windows\\Recent")) {
            for f in rd.flatten() {
                let name = f.file_name().to_string_lossy().into_owned();
                let Some(stem) = name.strip_suffix(".lnk") else { continue };
                // Files keep their extension in the shortcut's name; entries without one are folders and links.
                if !stem.contains('.') || stem.starts_with("ms-") || stem.contains("http") {
                    continue;
                }
                if let Ok(t) = f.metadata().and_then(|m| m.modified()) {
                    list.push((t, stem.to_string(), f.path().to_string_lossy().into_owned()));
                }
            }
        }
    }
    list.sort_few_by(|a, b| b.0.cmp(&a.0));
    let new: Vec<(String, String)> = list.into_iter().take(10).map(|(_, n, p)| (n, p)).collect();
    let mut e = extra();
    let changed = e.recents != new;
    e.recents = new;
    changed
}

/// `[widgets] city`; None until one is chosen, so nothing is sent anywhere by default. With `auto`: the place found last.
pub(crate) fn weather_city() -> Option<crate::places::Place> {
    crate::places::resolve(&super::core_c1::ini_string("widgets", "city", "", 200))
}

fn weather_auto() -> bool {
    super::core_c1::ini_string("widgets", "city", "", 200).trim().eq_ignore_ascii_case(crate::places::AUTO)
}

fn load_weather(auto: bool, city: Option<crate::places::Place>) -> bool {
    // The PC may have moved since the last forecast. Only the found town's position goes to the weather service.
    let city = if auto { crate::places::locate().map(|(p, _)| p).or(city) } else { city };
    let Some(city) = city else {
        let mut e = extra();
        let had = e.weather.take().is_some();
        e.weather_failed = false;
        return had;
    };
    let path = format!(
        "/v1/forecast?latitude={:.2}&longitude={:.2}&current=temperature_2m,weather_code,is_day&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=5",
        city.lat, city.lon
    );
    let new = super::lyrics::https_get("api.open-meteo.com", &path).and_then(|t| parse_weather(&t, &city.name));
    let mut e = extra();
    match new {
        Some(w) => {
            let changed = e.weather.as_ref() != Some(&w) || e.weather_failed;
            e.weather = Some(w);
            e.weather_failed = false;
            changed
        }
        None => {
            // Offline: keep the last forecast of the same city and try again soon.
            FEED_DUE[Feed::Weather as usize].store(tick_now() + 3 * 60_000, Ordering::Relaxed);
            if e.weather.as_ref().is_some_and(|w| w.city != city.name) {
                e.weather = None;
            }
            !std::mem::replace(&mut e.weather_failed, true)
        }
    }
}

fn parse_weather(text: &str, city: &str) -> Option<Weather> {
    let j = aether_shell_core::agent_json::Json::parse(text).ok()?;
    let cur = j.get("current");
    let daily = j.get("daily");
    let col = |k: &str| daily.get(k).arr().to_vec();
    let (dates, codes, hi, lo) = (col("time"), col("weather_code"), col("temperature_2m_max"), col("temperature_2m_min"));
    let mut days = Vec::new();
    for i in 0..dates.len().min(codes.len()).min(hi.len()).min(lo.len()) {
        let d = dates[i].str()?;
        let mut p = d.split('-').map(|x| x.parse::<i32>().unwrap_or(0));
        let (y, m, dd) = (p.next()?, p.next()?, p.next()?);
        let wd = (wl::days_from_civil(y, m as u32, dd as u32) + 4).rem_euclid(7) as i32; // 1970-01-01 was a Thursday
        days.push((wd, codes[i].int()?, lo[i].num()?, hi[i].num()?));
    }
    Some(Weather {
        city: city.to_string(),
        temp: cur.get("temperature_2m").num()?,
        code: cur.get("weather_code").int()?,
        day: cur.get("is_day").int().unwrap_or(1) != 0,
        days,
    })
}

/// `[widgets] news`, `stocks`, `sports`; empty until chosen, so nothing is sent anywhere by default.
fn online_source(f: Feed) -> String {
    super::core_c1::ini_string("widgets", f.widget(), "", 120).trim().to_ascii_lowercase()
}

fn load_news(id: &str) -> bool {
    let Some(n) = wl::NEWS.iter().find(|n| n.0 == id) else { return extra().news.put("", Some(Vec::new()), Feed::News) };
    let got = super::lyrics::https_get(n.2, n.3).map(|t| wl::rss(&t, 8)).filter(|l| !l.is_empty());
    extra().news.put(id, got, Feed::News)
}

fn load_stocks(set: &str) -> bool {
    let mut list = Vec::new();
    let want = wl::stock_list(set);
    for (sym, name) in &want {
        let path = format!("/v8/finance/chart/{}?range=1d&interval=15m", wl::symbol_url(sym));
        match super::lyrics::https_get("query1.finance.yahoo.com", &path).and_then(|t| parse_quote(&t, sym, name)) {
            Some(q) => list.push(q),
            // No connection: don't wait for every symbol in turn.
            None if list.is_empty() => break,
            None => {}
        }
    }
    let got = if want.is_empty() || !list.is_empty() { Some(list) } else { None };
    extra().stocks.put(set, got, Feed::Stocks)
}

fn parse_quote(text: &str, sym: &str, name: &str) -> Option<Quote> {
    let j = aether_shell_core::agent_json::Json::parse(text).ok()?;
    let r = j.get("chart").get("result").arr().first()?;
    let m = r.get("meta");
    let price = m.get("regularMarketPrice").num()?;
    let last = m.get("chartPreviousClose").num().or_else(|| m.get("previousClose").num()).filter(|p| *p != 0.0);
    let pct = match last {
        Some(p) => (price - p) / p * 100.0,
        None => m.get("regularMarketChangePercent").num().unwrap_or(0.0),
    };
    let quotes = r.get("indicators").get("quote").arr();
    let line = quotes.first().map(|q| q.get("close").arr().iter().filter_map(|v| v.num().map(|v| v as f32)).collect()).unwrap_or_default();
    Some(Quote { sym: sym.into(), name: name.into(), price, pct, line })
}

fn load_sports(id: &str) -> bool {
    let Some(l) = wl::LEAGUES.iter().find(|l| l.0 == id) else { return extra().sports.put("", Some(Vec::new()), Feed::Sports) };
    let path = format!("/apis/site/v2/sports/{}/scoreboard", l.2);
    let got = super::lyrics::https_get("site.api.espn.com", &path).and_then(|t| parse_games(&t, unix_now()));
    if got.as_ref().is_some_and(|g| g.iter().any(|g| g.state == 1)) {
        FEED_DUE[Feed::Sports as usize].store(tick_now() + 2 * 60_000, Ordering::Relaxed);
    }
    extra().sports.put(id, got, Feed::Sports)
}

/// Games being played first, then the next ones, then results. Results older than two weeks are left out.
fn parse_games(text: &str, now: i64) -> Option<Vec<Game>> {
    let j = aether_shell_core::agent_json::Json::parse(text).ok()?;
    if j.get("events").is_null() {
        return None;
    }
    let mut out = Vec::new();
    for e in j.get("events").arr() {
        let Some(comp) = e.get("competitions").arr().first() else { continue };
        let side = |which: &str| {
            let t = comp.get("competitors").arr().iter().find(|t| t.get("homeAway").str() == Some(which))?;
            let name = t.get("team").get("shortDisplayName").str().or_else(|| t.get("team").get("abbreviation").str())?;
            Some((name.to_string(), t.get("score").str().unwrap_or("").to_string()))
        };
        let (Some(home), Some(away)) = (side("home"), side("away")) else { continue };
        let st = e.get("status").get("type");
        let state = match st.get("state").str() {
            Some("pre") => 0,
            Some("in") => 1,
            _ => 2,
        };
        let at = e.get("date").str().and_then(wl::iso_date).unwrap_or(0);
        if state == 2 && now - at > 14 * 86_400 {
            continue;
        }
        out.push(Game { side: [home, away], at, state, note: st.get("shortDetail").str().unwrap_or("").to_string() });
    }
    out.sort_few_by_key(|g| match g.state {
        1 => (0, g.at),
        0 => (1, g.at),
        _ => (2, -g.at),
    });
    Some(out)
}

/// `[widgets] photos`, or the user's Pictures folder.
fn photo_folder() -> String {
    let set = super::core_c1::ini_string("widgets", "photos", "", 260);
    if !set.trim().is_empty() && std::path::Path::new(set.trim()).is_dir() {
        return set.trim().to_string();
    }
    known_folder(&windows::Win32::UI::Shell::FOLDERID_Pictures)
}

fn known_folder(id: &windows::core::GUID) -> String {
    use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    // SAFETY: the returned string is copied, then freed.
    unsafe {
        let Ok(p) = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) else { return String::new() };
        let s = p.to_string().unwrap_or_default();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const c_void));
        s
    }
}

/// Pick another picture (never the same one twice in a row) and load it through the shell's thumbnail service,
/// which knows about rotation and HEIC.
fn load_photo(folder: &str) -> bool {
    use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY};
    let mut files: Vec<String> = Vec::new();
    let mut dirs = vec![(std::path::PathBuf::from(folder), 0)];
    let mut seen = 0;
    while let Some((d, depth)) = dirs.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for f in rd.flatten() {
            seen += 1;
            if seen > 4000 {
                dirs.clear();
                break;
            }
            let Ok(ft) = f.file_type() else { continue };
            let p = f.path();
            if ft.is_dir() {
                let skip = f.file_name().to_string_lossy().to_ascii_lowercase().contains("screenshot");
                if depth < 2 && !skip {
                    dirs.push((p, depth + 1));
                }
            } else if p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                ["jpg", "jpeg", "png", "webp", "heic"].iter().any(|x| e.eq_ignore_ascii_case(x))
            }) {
                // Online-only OneDrive files would be downloaded just to be shown: skip them.
                use std::os::windows::fs::MetadataExt;
                if f.metadata().is_ok_and(|m| m.file_attributes() & 0x0044_1000 == 0) {
                    files.push(p.to_string_lossy().into_owned());
                }
            }
        }
    }
    let last = extra().photo.path.clone();
    if files.len() > 1 {
        files.retain(|f| *f != last);
    }
    if files.is_empty() {
        let mut e = extra();
        return !std::mem::replace(&mut e.photo_none, true);
    }
    let start = (tick_now() as usize).wrapping_mul(2_654_435_761) >> 7;
    for i in 0..files.len().min(4) {
        let path = &files[(start + i * 7) % files.len()];
        let wide = to_wide_z(path);
        // SAFETY: `wide` outlives the call; the bitmap is freed after its pixels are copied.
        let hb = unsafe {
            SHCreateItemFromParsingName::<_, _, IShellItemImageFactory>(pcw(&wide), None)
                .and_then(|f| f.GetImage(SIZE { cx: 640, cy: 640 }, SIIGBF_BIGGERSIZEOK | SIIGBF_THUMBNAILONLY))
        };
        let Ok(hb) = hb else { continue };
        let got = bitmap_pixels(hb);
        unsafe {
            let _ = DeleteObject(HGDIOBJ(hb.0));
        }
        if let Some((w, h, px)) = got {
            let mut e = extra();
            let serial = e.photo.serial.wrapping_add(1);
            e.photo = Photo { path: path.clone(), w, h, px, serial };
            e.photo_none = false;
            return true;
        }
    }
    let mut e = extra();
    let shown = e.photo.w > 0;
    !shown && !std::mem::replace(&mut e.photo_none, true)
}

fn bitmap_pixels(hb: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    use windows::Win32::Graphics::Gdi::{GetDIBits, GetObjectW, BITMAP};
    let mut bm = BITMAP::default();
    // SAFETY: valid bitmap handle; the buffer is sized for 32-bit rows.
    unsafe {
        if GetObjectW(HGDIOBJ(hb.0), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut c_void)) == 0 {
            return None;
        }
        let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
        if w <= 0 || h <= 0 || w > 4096 || h > 4096 {
            return None;
        }
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let n = GetDIBits(dc, hb, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if n == 0 {
            return None;
        }
        for p in px.chunks_exact_mut(4) {
            p[3] = 255; // photos are opaque
        }
        Some((w as u32, h as u32, px))
    }
}

// ---- UI-thread samples ----

const HIST_LEN: usize = 48;
/// CPU, memory, GPU (percent), then download and upload (bytes per second); newest last.
static HIST: SyncCell<RefCell<[Vec<f32>; 5]>> = SyncCell::new(RefCell::new([const { Vec::new() }; 5]));
/// Last byte counters and their time.
static NET_LAST: SyncCell<Cell<(u64, u64, u64)>> = SyncCell::new(Cell::new((0, 0, 0)));

fn hist_push(i: usize, v: f32) {
    let mut h = HIST.borrow_mut();
    if h[i].len() >= HIST_LEN {
        h[i].remove(0);
    }
    h[i].push(v);
}

pub(crate) fn hist(i: usize) -> Vec<f32> {
    HIST.borrow()[i].clone()
}

fn net_sample() {
    let (rx, tx) = aether_sensors::sample_net_totals();
    let now = tick_now();
    let (r0, t0, at) = NET_LAST.get();
    NET_LAST.set((rx, tx, now));
    let dt = now.saturating_sub(at) as f32 / 1000.0;
    // First sample, a long gap, or an adapter that came or went: no honest speed to show.
    if at != 0 && (0.2..30.0).contains(&dt) && rx >= r0 && tx >= t0 {
        hist_push(3, (rx - r0) as f32 / dt);
        hist_push(4, (tx - t0) as f32 / dt);
    }
}

const SAMPLED: [&str; 5] = ["system", "cpu", "memory", "gpu", "network"];

/// On the desktop, shown, and not under a maximized window.
fn wg_visible(id: &str) -> bool {
    let ids = SLOT_IDS.borrow();
    let pills = PILLS.borrow();
    ids.iter().enumerate().any(|(slot, s)| {
        s.as_deref().is_some_and(|s| wg_kind(s) == id)
            && pills.get(wg_slot_to_pill(slot) as usize).is_some_and(|p| !p.h.0.is_null() && p.shown && !widget_covered(p))
    })
}

/// `T_SYSW`: one sample for every system widget on screen.
pub fn widgets_on_sample() {
    sys_sample();
    hist_push(0, CPU.get().max(0.0));
    hist_push(1, RAM.get().max(0.0));
    hist_push(2, GPU.get().max(0.0));
    if wg_visible("network") || super::hooks::bar_live(crate::bar_plan::Part::Speed) {
        net_sample();
    }
    for id in SAMPLED {
        invalidate_widget_by_id(id);
    }
    if super::state::BAR_STAT.get() {
        bar_widget_repaint(super::state::IT_STAT);
    }
    if super::hooks::bar_live(crate::bar_plan::Part::Speed) {
        bar_widget_repaint(IT_SPEED);
    }
}

/// `T_WGSEC`: widgets with a moving second hand, active media playback timeline, or focus countdown.
pub fn widgets_on_second() {
    super::hooks::focus_end_if_due(); // only matters where there is no notch
    invalidate_widget_by_id("analog");
    if flip_seconds_active() {
        invalidate_widget_by_id("flipclock");
    }
    if MEDIA.borrow().status == 4 {
        invalidate_widget_by_id("media");
        // Without time and line nothing on it moves.
        if super::hooks::bar_live(crate::bar_plan::Part::Music) && (look_on(Look::SongTime) || look_on(Look::SongLine)) {
            bar_widget_repaint(IT_MUSIC);
        }
    }
    invalidate_widget_by_id("timer");
    if super::hooks::bar_live(crate::bar_plan::Part::Timer) {
        bar_widget_repaint(IT_TIMER);
    }
}

/// The volume changed.
pub fn widgets_on_volume() {
    invalidate_widget_by_id("sound");
}

fn todo_path() -> String {
    format!("{}\\todo.txt", DIR.borrow())
}

/// To-do and sticky files as last read: (size, modified, text).
static TEXT_CACHE: SyncCell<RefCell<Vec<(String, u64, u64, String)>>> = SyncCell::new(RefCell::new(Vec::new()));

/// A small text file, read again only when it changed.
fn cached_text(path: &str) -> String {
    let (sz, mt) = std::fs::metadata(path).map_or((0, 0), |m| {
        let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
        (m.len(), t)
    });
    let mut c = TEXT_CACHE.borrow_mut();
    if let Some(e) = c.iter_mut().find(|e| e.0 == path) {
        if (e.1, e.2) != (sz, mt) {
            (e.1, e.2) = (sz, mt);
            e.3 = if sz > 256 * 1024 { String::new() } else { std::fs::read_to_string(path).unwrap_or_default() };
        }
        return e.3.clone();
    }
    let text = if sz == 0 || sz > 256 * 1024 { String::new() } else { std::fs::read_to_string(path).unwrap_or_default() };
    c.push((path.to_string(), sz, mt, text.clone()));
    text
}

/// Local time in a Windows time zone: (hour, minute, day difference to here).
fn zone_time(key: &str) -> Option<(i32, i32, i32)> {
    use windows::Win32::System::SystemInformation::GetSystemTime;
    use windows::Win32::System::Time::{EnumDynamicTimeZoneInformation, SystemTimeToTzSpecificLocalTimeEx, DYNAMIC_TIME_ZONE_INFORMATION};
    static ZONES: SyncCell<RefCell<Vec<(String, DYNAMIC_TIME_ZONE_INFORMATION)>>> = SyncCell::new(RefCell::new(Vec::new()));
    if ZONES.borrow().is_empty() {
        let mut v = Vec::new();
        for i in 0..400 {
            let mut z = DYNAMIC_TIME_ZONE_INFORMATION::default();
            // SAFETY: output structure owned here.
            if unsafe { EnumDynamicTimeZoneInformation(i, &mut z) } != 0 {
                break;
            }
            let name = from_wide(&z.TimeZoneKeyName);
            v.push((name, z));
        }
        *ZONES.borrow_mut() = v;
    }
    let z = ZONES.borrow().iter().find(|(n, _)| n == key).map(|(_, z)| *z)?;
    let (utc, here) = unsafe { (GetSystemTime(), GetLocalTime()) };
    let mut out = SYSTEMTIME::default();
    // SAFETY: all structures are owned here.
    unsafe { SystemTimeToTzSpecificLocalTimeEx(Some(&z), &utc, &mut out) }.ok()?;
    let day = |t: &SYSTEMTIME| wl::days_from_civil(t.wYear as i32, t.wMonth as u32, t.wDay as u32);
    Some((out.wHour as i32, out.wMinute as i32, (day(&out) - day(&here)) as i32))
}

fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forecast_is_read() {
        // Shortened answer of api.open-meteo.com.
        let t = r#"{"current":{"time":"2026-12-23T09:15","interval":900,"temperature_2m":27.6,"weather_code":53,"is_day":1},
            "daily":{"time":["2026-12-23","2026-12-24"],"weather_code":[95,81],"temperature_2m_max":[29.7,30.0],"temperature_2m_min":[25.1,24.3]}}"#;
        let w = parse_weather(t, "Jakarta").unwrap();
        assert_eq!((w.temp, w.code, w.day), (27.6, 53, true));
        assert_eq!(w.days, [(3, 95, 25.1, 29.7), (4, 81, 24.3, 30.0)]);
        assert!(parse_weather("{\"error\":true}", "Jakarta").is_none());
        assert!(parse_weather("not json", "Jakarta").is_none());
    }

    #[test]
    fn quotes_and_games_are_read() {
        let q = parse_quote(
            r#"{"chart":{"result":[{"meta":{"regularMarketPrice":110.0,"chartPreviousClose":100.0},"indicators":{"quote":[{"close":[100.5,null,110]}]}}],"error":null}}"#,
            "BBCA.JK",
            "Bank Central Asia",
        )
        .unwrap();
        assert_eq!((q.price, q.pct.round(), q.line.len()), (110.0, 10.0, 2));
        assert!(parse_quote(r#"{"chart":{"result":null,"error":{"code":"Not Found"}}}"#, "X", "X").is_none());
        let game = |date: &str, state: &str, a: &str| {
            format!(
                r#"{{"date":"{date}","status":{{"type":{{"state":"{state}","shortDetail":"FT"}}}},"competitions":[{{"competitors":[{{"homeAway":"home","team":{{"shortDisplayName":"{a}"}},"score":"2"}},{{"homeAway":"away","team":{{"abbreviation":"XX"}},"score":"1"}}]}}]}}"#
            )
        };
        let text = format!(
            r#"{{"events":[{},{},{},{}]}}"#,
            game("2026-12-22T12:00Z", "post", "Done"),
            game("2026-12-24T12:00Z", "pre", "Next"),
            game("2026-12-23T12:00Z", "in", "Live"),
            game("2025-12-23T12:00Z", "post", "Ancient")
        );
        let now = wl::iso_date("2026-12-23T13:00Z").unwrap();
        let g = parse_games(&text, now).unwrap();
        assert_eq!(g.iter().map(|g| g.side[0].0.as_str()).collect::<Vec<_>>(), ["Live", "Next", "Done"]);
        assert_eq!(g[0].side[1], ("XX".into(), "1".into()));
        assert!(parse_games("{}", now).is_none());
    }

    #[test]
    fn zones_resolve() {
        for c in wl::CITIES {
            assert!(zone_time(c.zone).is_some(), "{}: {}", c.name, c.zone);
        }
        let (jkt, tokyo) = (zone_time("SE Asia Standard Time").unwrap(), zone_time("Tokyo Standard Time").unwrap());
        assert_eq!((tokyo.0 - jkt.0).rem_euclid(24), 2);
    }

    #[test]
    fn dates_round_trip() {
        for z in [0i64, 11_016, 11_017, 20_810, 21_000] {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(wl::days_from_civil(y, m, d), z);
        }
    }

    #[test]
    fn cards_on_the_shelf_never_overlap() {
        let sizes = [(150.0, 150.0), (316.0, 150.0), (300.0, 420.0), (900.0, 60.0), (150.0, 0.0)];
        let (row, all) = shelf_row(&sizes, 104.0, 96.0, 14.0);
        for w in row.windows(2) {
            assert!(w[0].0 + w[0].1 + 13.9 <= w[1].0, "{row:?}");
        }
        assert!(row.iter().all(|c| c.1 >= 96.0 && c.1 <= 229.0));
        assert!((row[4].0 + row[4].1 - all).abs() < 0.1);
        assert_eq!(shelf_row(&[], 104.0, 96.0, 14.0), (vec![], 0.0));
    }

    #[test]
    fn a_copy_is_the_same_kind_of_widget() {
        assert_eq!(wg_kind("clock-2"), "clock");
        assert_eq!(wg_kind("calendar"), "calendar");
        assert_eq!(wg_kind("somebody-elses-2"), "somebody-elses-2");
    }
}
