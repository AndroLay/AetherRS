//! Facts and small calculations behind the desktop widgets. No Win32, tested in `tests/widget_logic.rs`.

/// A place for the weather and world clock widgets.
pub struct City {
    pub id: &'static str,
    pub name: &'static str,
    /// Windows time zone key.
    pub zone: &'static str,
    pub lat: f32,
    pub lon: f32,
}

const fn c(id: &'static str, name: &'static str, zone: &'static str, lat: f32, lon: f32) -> City {
    City { id, name, zone, lat, lon }
}

pub const CITIES: &[City] = &[
    c("jakarta", "Jakarta", "SE Asia Standard Time", -6.21, 106.85),
    c("bandung", "Bandung", "SE Asia Standard Time", -6.91, 107.61),
    c("semarang", "Semarang", "SE Asia Standard Time", -6.97, 110.42),
    c("yogyakarta", "Yogyakarta", "SE Asia Standard Time", -7.80, 110.37),
    c("surabaya", "Surabaya", "SE Asia Standard Time", -7.26, 112.75),
    c("malang", "Malang", "SE Asia Standard Time", -7.98, 112.63),
    c("medan", "Medan", "SE Asia Standard Time", 3.59, 98.67),
    c("palembang", "Palembang", "SE Asia Standard Time", -2.99, 104.76),
    c("pontianak", "Pontianak", "SE Asia Standard Time", -0.03, 109.33),
    c("denpasar", "Denpasar", "Singapore Standard Time", -8.65, 115.22),
    c("makassar", "Makassar", "Singapore Standard Time", -5.15, 119.43),
    c("balikpapan", "Balikpapan", "Singapore Standard Time", -1.24, 116.85),
    c("jayapura", "Jayapura", "Tokyo Standard Time", -2.53, 140.72),
    c("singapore", "Singapore", "Singapore Standard Time", 1.35, 103.82),
    c("kualalumpur", "Kuala Lumpur", "Singapore Standard Time", 3.139, 101.69),
    c("bangkok", "Bangkok", "SE Asia Standard Time", 13.76, 100.50),
    c("manila", "Manila", "Singapore Standard Time", 14.60, 120.98),
    c("hongkong", "Hong Kong", "China Standard Time", 22.32, 114.17),
    c("beijing", "Beijing", "China Standard Time", 39.90, 116.41),
    c("seoul", "Seoul", "Korea Standard Time", 37.57, 126.98),
    c("tokyo", "Tokyo", "Tokyo Standard Time", 35.68, 139.69),
    c("sydney", "Sydney", "AUS Eastern Standard Time", -33.87, 151.21),
    c("delhi", "New Delhi", "India Standard Time", 28.61, 77.21),
    c("dubai", "Dubai", "Arabian Standard Time", 25.20, 55.27),
    c("mecca", "Mecca", "Arab Standard Time", 21.39, 39.86),
    c("istanbul", "Istanbul", "Turkey Standard Time", 41.01, 28.98),
    c("cairo", "Cairo", "Egypt Standard Time", 30.04, 31.24),
    c("london", "London", "GMT Standard Time", 51.51, -0.13),
    c("paris", "Paris", "Romance Standard Time", 48.86, 2.35),
    c("berlin", "Berlin", "W. Europe Standard Time", 52.52, 13.41),
    c("amsterdam", "Amsterdam", "W. Europe Standard Time", 52.37, 4.90),
    c("newyork", "New York", "Eastern Standard Time", 40.71, -74.01),
    c("toronto", "Toronto", "Eastern Standard Time", 43.65, -79.38),
    c("chicago", "Chicago", "Central Standard Time", 41.88, -87.63),
    c("losangeles", "Los Angeles", "Pacific Standard Time", 34.05, -118.24),
    c("saopaulo", "Sao Paulo", "E. South America Standard Time", -23.55, -46.63),
];

pub fn city(id: &str) -> Option<&'static City> {
    let id = id.trim().to_ascii_lowercase();
    CITIES.iter().find(|c| c.id == id)
}

/// World clock cities when none are chosen.
pub const WORLD_DEFAULT: [&str; 4] = ["jakarta", "london", "newyork", "tokyo"];

/// Days since 1970-01-01 (proleptic Gregorian).
pub fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// (day of the year from 1, days in the year).
pub fn year_progress(y: i32, m: u32, d: u32) -> (i64, i64) {
    let start = days_from_civil(y, 1, 1);
    (days_from_civil(y, m, d) - start + 1, days_from_civil(y + 1, 1, 1) - start)
}

/// Age of the moon as a fraction of its cycle: 0 = new, 0.5 = full. `unix` = seconds since 1970 (UTC).
pub fn moon_phase(unix: i64) -> f64 {
    // New moon of 2000-01-06 18:14 UTC; mean length of the cycle.
    const NEW_MOON: f64 = 947_182_440.0;
    const CYCLE: f64 = 29.530_588_853 * 86_400.0;
    ((unix as f64 - NEW_MOON) / CYCLE).rem_euclid(1.0)
}

pub fn moon_name(phase: f64) -> &'static str {
    const NAMES: [&str; 8] = [
        "New Moon", "Waxing Crescent", "First Quarter", "Waxing Gibbous", "Full Moon", "Waning Gibbous", "Last Quarter", "Waning Crescent",
    ];
    NAMES[((phase * 8.0 + 0.5).floor() as usize) % 8]
}

/// Lit part of the disc, 0..1.
pub fn moon_lit(phase: f64) -> f64 {
    (1.0 - (phase * std::f64::consts::TAU).cos()) / 2.0
}

/// Whole days until the next full moon (0 = today).
pub fn days_to_full(phase: f64) -> i64 {
    let left = (0.5 - phase).rem_euclid(1.0) * 29.530_588_853;
    if left > 29.0 { 0 } else { left.round() as i64 }
}

/// What a WMO weather code looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sky {
    Clear,
    PartlyCloudy,
    Cloudy,
    Fog,
    Rain,
    Snow,
    Storm,
}

pub fn sky(code: i64) -> Sky {
    match code {
        0 | 1 => Sky::Clear,
        2 => Sky::PartlyCloudy,
        45 | 48 => Sky::Fog,
        51..=67 | 80..=82 => Sky::Rain,
        71..=77 | 85 | 86 => Sky::Snow,
        95..=99 => Sky::Storm,
        _ => Sky::Cloudy,
    }
}

pub fn sky_text(code: i64) -> &'static str {
    match code {
        0 => "Clear skies",
        1 => "Mostly clear",
        2 => "Partly cloudy",
        3 => "Cloudy",
        45 | 48 => "Fog",
        51..=57 => "Drizzle",
        61 | 80 => "Light rain",
        63 | 81 => "Rain",
        65..=67 | 82 => "Heavy rain",
        71..=77 | 85 | 86 => "Snow",
        95..=99 => "Thunderstorm",
        _ => "Cloudy",
    }
}

/// 1.5 GB, 820 MB, 12 KB.
pub fn size_text(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1e12 {
        format!("{:.1} TB", b / 1_099_511_627_776.0)
    } else if b >= 1_073_741_824.0 {
        let g = b / 1_073_741_824.0;
        if g >= 100.0 { format!("{g:.0} GB") } else { format!("{g:.1} GB") }
    } else if b >= 1_048_576.0 {
        format!("{:.0} MB", b / 1_048_576.0)
    } else if bytes == 0 {
        "0 KB".into()
    } else {
        format!("{:.0} KB", (b / 1024.0).max(1.0))
    }
}

/// Network speed from bytes per second.
pub fn speed_text(bps: f32) -> String {
    if bps >= 1_048_576.0 {
        format!("{:.1} MB/s", bps / 1_048_576.0)
    } else if bps >= 1024.0 {
        format!("{:.0} KB/s", bps / 1024.0)
    } else {
        format!("{bps:.0} B/s")
    }
}

/// One line of the to-do file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Todo {
    pub line: usize,
    pub done: bool,
    pub text: String,
}

fn todo_box(line: &str) -> Option<(usize, bool)> {
    let t = line.trim_start();
    let at = line.len() - t.len();
    let rest = t.strip_prefix("- ").or_else(|| t.strip_prefix("* "));
    let (body, off) = match rest {
        Some(r) => (r, at + 2),
        None => (t, at),
    };
    let b = body.as_bytes();
    (b.len() >= 3 && b[0] == b'[' && b[2] == b']').then(|| (off + 1, matches!(b[1], b'x' | b'X')))
}

/// `- [ ] task` and `- [x] done`; plain lines count as open tasks. Blank lines and `#` comments are skipped.
pub fn todo_parse(text: &str) -> Vec<Todo> {
    text.lines()
        .enumerate()
        .filter_map(|(line, raw)| {
            let t = raw.trim();
            if t.is_empty() || t.starts_with('#') {
                return None;
            }
            let (done, body) = match todo_box(raw) {
                Some((at, done)) => (done, raw[at + 2..].trim()),
                None => (false, t.trim_start_matches(['-', '*']).trim()),
            };
            (!body.is_empty()).then(|| Todo { line, done, text: body.to_string() })
        })
        .collect()
}

/// Tick or untick the task on `line`; every other byte of the file stays as it was. None when the line changed.
pub fn todo_toggle(text: &str, line: usize, expect: &str) -> Option<String> {
    let item = todo_parse(text).into_iter().find(|t| t.line == line && t.text == expect)?;
    let mut out = String::with_capacity(text.len() + 6);
    for (i, l) in text.split_inclusive('\n').enumerate() {
        if i != line {
            out.push_str(l);
            continue;
        }
        let body = l.trim_end_matches(['\r', '\n']);
        let end = &l[body.len()..];
        match todo_box(body) {
            Some((at, done)) => {
                out.push_str(&body[..at]);
                out.push(if done { ' ' } else { 'x' });
                out.push_str(&body[at + 1..]);
            }
            None => {
                out.push_str("- [x] ");
                out.push_str(&item.text);
            }
        }
        out.push_str(end);
    }
    Some(out)
}

/// Short lines written for AetherRS; one per day.
pub const THOUGHTS: &[&str] = &[
    "Small steps still move you forward.",
    "Finish one thing before opening another.",
    "A clear desk makes room for a clear idea.",
    "Rest is part of the work.",
    "Ask the simple question first.",
    "Done today beats perfect someday.",
    "Name the problem and half of it is gone.",
    "Leave things a little better than you found them.",
    "Slow is fine. Stopping is the hard part to undo.",
    "Write it down so your mind can let go.",
    "The best plan is the one you start.",
    "Curiosity is a good place to begin.",
    "Fix the cause, not only the symptom.",
    "Some days the win is simply showing up.",
    "Look twice, change once.",
    "Make it work, then make it kind.",
    "You learn the path by walking it.",
    "Quiet hours grow loud results.",
    "Keep what helps. Let go of what doesn't.",
    "Progress hides inside ordinary days.",
    "A short pause can save a long detour.",
    "Good habits are gifts to your future self.",
    "Try the door before you build a ladder.",
    "Every expert once had a first day.",
    "Attention is the rarest thing you can give.",
    "Begin where you are.",
    "What you repeat, you become good at.",
    "Clear words are a form of respect.",
];

pub fn thought(days: i64) -> &'static str {
    THOUGHTS[days.rem_euclid(THOUGHTS.len() as i64) as usize]
}

/// "in 5 min", "in 2 h 10 min", "now".
pub fn until_text(min: i32) -> String {
    match min {
        i32::MIN..=0 => "now".into(),
        1..=59 => format!("in {min} min"),
        _ if min % 60 == 0 => format!("in {} h", min / 60),
        _ => format!("in {} h {} min", min / 60, min % 60),
    }
}

/// The part of a `sw` x `sh` picture that fills a `dw` x `dh` frame without stretching: left, top, right, bottom.
pub fn cover(sw: f32, sh: f32, dw: f32, dh: f32) -> [f32; 4] {
    if sw <= 0.0 || sh <= 0.0 || dw <= 0.0 || dh <= 0.0 {
        return [0.0; 4];
    }
    let k = (dw / sw).max(dh / sh);
    let (w, h) = (dw / k, dh / k);
    [(sw - w) / 2.0, (sh - h) / 2.0, (sw + w) / 2.0, (sh + h) / 2.0]
}

// ---------------------------------------------------------------- news, markets, sports

/// (id, name, host, path) of the news sources in Settings. Nothing is fetched until one is chosen.
pub const NEWS: &[(&str, &str, &str, &str)] = &[
    ("antara", "ANTARA News", "www.antaranews.com", "/rss/terkini.xml"),
    ("cnnid", "CNN Indonesia", "www.cnnindonesia.com", "/nasional/rss"),
    ("bbcworld", "BBC World", "feeds.bbci.co.uk", "/news/world/rss.xml"),
    ("bbctech", "BBC Technology", "feeds.bbci.co.uk", "/news/technology/rss.xml"),
    ("aljazeera", "Al Jazeera", "www.aljazeera.com", "/xml/rss/all.xml"),
];

/// (id, name, path on ESPN's score service)
pub const LEAGUES: &[(&str, &str, &str)] = &[
    ("epl", "Premier League", "soccer/eng.1"),
    ("ucl", "Champions League", "soccer/uefa.champions"),
    ("laliga", "La Liga", "soccer/esp.1"),
    ("seriea", "Serie A", "soccer/ita.1"),
    ("bundesliga", "Bundesliga", "soccer/ger.1"),
    ("nba", "NBA", "basketball/nba"),
];

/// One market group: `(id, display_name, [(symbol, name)])`.
pub type MarketGroup = (&'static str, &'static str, &'static [(&'static str, &'static str)]);

/// (id, name, [(symbol, name)])
pub const MARKETS: &[MarketGroup] = &[
    ("indonesia", "Indonesia", &[
        ("^JKSE", "IDX Composite"), ("BBCA.JK", "Bank Central Asia"), ("BBRI.JK", "Bank Rakyat"), ("BMRI.JK", "Bank Mandiri"),
        ("TLKM.JK", "Telkom"), ("ASII.JK", "Astra"),
    ]),
    ("world", "World indexes", &[
        ("^GSPC", "S&P 500"), ("^IXIC", "Nasdaq"), ("^DJI", "Dow Jones"), ("^N225", "Nikkei 225"), ("^FTSE", "FTSE 100"), ("^HSI", "Hang Seng"),
    ]),
    ("tech", "US technology", &[
        ("AAPL", "Apple"), ("MSFT", "Microsoft"), ("NVDA", "Nvidia"), ("GOOGL", "Alphabet"), ("AMZN", "Amazon"), ("META", "Meta"),
    ]),
    ("currency", "Currencies in rupiah", &[
        ("USDIDR=X", "US dollar"), ("EURIDR=X", "Euro"), ("SGDIDR=X", "Singapore dollar"), ("MYRIDR=X", "Ringgit"), ("JPYIDR=X", "Yen"),
        ("AUDIDR=X", "Australian dollar"),
    ]),
    ("crypto", "Crypto", &[
        ("BTC-USD", "Bitcoin"), ("ETH-USD", "Ethereum"), ("SOL-USD", "Solana"), ("XRP-USD", "XRP"), ("BNB-USD", "BNB"), ("DOGE-USD", "Dogecoin"),
    ]),
];

/// The symbols for `[widgets] stocks`: a list from `MARKETS`, or your own such as `BBCA.JK, AAPL`. At most six.
pub fn stock_list(set: &str) -> Vec<(String, String)> {
    let set = set.trim();
    if let Some(m) = MARKETS.iter().find(|m| m.0.eq_ignore_ascii_case(set)) {
        return m.2.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    }
    set.split(',')
        .map(|x| x.trim().to_ascii_uppercase())
        .filter(|x| !x.is_empty() && x.len() <= 16 && x.chars().all(|c| c.is_ascii_alphanumeric() || "^.=-".contains(c)))
        .take(6)
        .map(|x| (x.clone(), x))
        .collect()
}

/// A symbol inside a web address.
pub fn symbol_url(sym: &str) -> String {
    sym.replace('^', "%5E").replace('=', "%3D")
}

/// 7,412.35 / 5,975 / 0.0842: fewer decimals for larger numbers.
pub fn price_text(v: f64) -> String {
    let dec = match v.abs() {
        x if x >= 10_000.0 => 0,
        x if x >= 1.0 => 2,
        _ => 4,
    };
    let t = format!("{:.*}", dec, v.abs());
    let (int, frac) = t.split_once('.').unwrap_or((&t, ""));
    let mut out = String::new();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if !frac.is_empty() && frac.bytes().any(|b| b != b'0') {
        out.push('.');
        out.push_str(frac);
    }
    if v < 0.0 { format!("-{out}") } else { out }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Story {
    pub title: String,
    pub link: String,
    /// Unix time, 0 when the feed doesn't say.
    pub at: i64,
}

fn tag<'a>(x: &'a str, name: &str) -> Option<&'a str> {
    let at = x.find(&format!("<{name}")).filter(|i| matches!(x.as_bytes().get(i + name.len() + 1), Some(b'>' | b' ')))?;
    let from = at + x[at..].find('>')? + 1;
    let to = from + x[from..].find(&format!("</{name}>"))?;
    Some(x[from..to].trim())
}

/// The stories of an RSS feed, newest first as the source lists them.
pub fn rss(x: &str, max: usize) -> Vec<Story> {
    let mut out = Vec::new();
    for item in x.split("<item").skip(1) {
        let item = item.split("</item>").next().unwrap_or("");
        let plain = |t: &str| {
            let t = t.strip_prefix("<![CDATA[").and_then(|t| t.strip_suffix("]]>")).unwrap_or(t);
            // Feeds often escape twice ("&amp;#8217;").
            let once = crate::xml_text(t);
            crate::xml_text(&once).split_whitespace().collect::<Vec<_>>().join(" ")
        };
        let (title, link) = (tag(item, "title").map(plain).unwrap_or_default(), tag(item, "link").map(plain).unwrap_or_default());
        if title.is_empty() || !web_link(&link) {
            continue;
        }
        out.push(Story { title, link, at: tag(item, "pubDate").and_then(|t| http_date(&plain(t))).unwrap_or(0) });
        if out.len() == max {
            break;
        }
    }
    out
}

/// Only plain web addresses are ever opened from a feed.
pub fn web_link(l: &str) -> bool {
    (l.starts_with("https://") || l.starts_with("http://")) && l.len() < 2000 && !l.contains(|c: char| c.is_whitespace() || c.is_control() || "\"<>\\^`{|}".contains(c))
}

/// "Wed, 23 Dec 2026 07:10:00 +0700" to Unix time.
pub fn http_date(t: &str) -> Option<i64> {
    let t = t.split_once(", ").map_or(t, |x| x.1);
    let mut w = t.split_whitespace();
    let day: u32 = w.next()?.parse().ok()?;
    let mon = w.next()?;
    let m = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"].iter().position(|x| mon.starts_with(x))? as u32 + 1;
    let year: i32 = w.next()?.parse().ok()?;
    let mut hms = w.next()?.split(':').map(|x| x.parse::<i64>().ok());
    let (h, mi, s) = (hms.next()??, hms.next()??, hms.next().flatten().unwrap_or(0));
    let zone = w.next().unwrap_or("GMT");
    let off = match zone.as_bytes() {
        [sign @ (b'+' | b'-'), rest @ ..] if rest.len() == 4 => {
            let n: i64 = zone[1..].parse().ok()?;
            (n / 100 * 3600 + n % 100 * 60) * if *sign == b'-' { -1 } else { 1 }
        }
        _ => 0,
    };
    Some(days_from_civil(year, m, day) * 86_400 + h * 3600 + mi * 60 + s - off)
}

/// "2026-12-23T12:00Z" to Unix time.
pub fn iso_date(t: &str) -> Option<i64> {
    let n = |r: std::ops::Range<usize>| t.get(r)?.parse::<i64>().ok();
    Some(days_from_civil(n(0..4)? as i32, n(5..7)? as u32, n(8..10)? as u32) * 86_400 + n(11..13)? * 3600 + n(14..16)? * 60)
}

/// "now", "12 min", "3 h", "2 d".
pub fn age_text(sec: i64) -> String {
    match sec {
        i64::MIN..=59 => "now".into(),
        60..=3599 => format!("{} min", sec / 60),
        3600..=86_399 => format!("{} h", sec / 3600),
        _ => format!("{} d", sec / 86_400),
    }
}
