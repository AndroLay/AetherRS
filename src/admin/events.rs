//! Reading Windows' event logs: every log Windows has, with filters, the full message, repeated events as one line, and
//! everything that happened around a moment. Reading only; nothing is cleared or changed.

use crate::wide::{pcw, to_wide_z};
use windows::core::PCWSTR;
use windows::Win32::System::EventLog::{
    EvtClose, EvtFormatMessage, EvtFormatMessageEvent, EvtNext, EvtNextChannelPath, EvtOpenChannelEnum, EvtOpenPublisherMetadata, EvtQuery, EvtQueryChannelPath,
    EvtQueryReverseDirection, EvtRender, EvtRenderEventXml, EVT_HANDLE,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    Critical,
    Error,
    Warning,
    Info,
    Detail,
}

impl Level {
    pub fn of(n: u32) -> Self {
        match n {
            1 => Self::Critical,
            2 => Self::Error,
            3 => Self::Warning,
            5 => Self::Detail,
            _ => Self::Info,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Critical => "Critical",
            Self::Error => "Error",
            Self::Warning => "Warning",
            Self::Info => "Information",
            Self::Detail => "Detail",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub level: Level,
    pub id: u32,
    pub source: String,
    pub log: String,
    /// As Windows writes it: 2026-12-24T03:00:21.026Z
    pub time: String,
    pub number: u64,
    pub message: String,
}

/// Which events are wanted. Everything empty = all.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wish {
    /// This level and everything worse.
    pub level: Option<Level>,
    pub hours: Option<u32>,
    pub id: Option<u32>,
    pub source: String,
    /// From and to, in the way Windows writes times.
    pub between: Option<(String, String)>,
}

/// The question in Windows' own language for it.
pub fn question(w: &Wish) -> String {
    let mut parts = Vec::new();
    match w.level {
        Some(Level::Critical) => parts.push("Level=1".to_string()),
        Some(Level::Error) => parts.push("(Level=1 or Level=2)".into()),
        Some(Level::Warning) => parts.push("(Level=1 or Level=2 or Level=3)".into()),
        _ => {}
    }
    if let Some(id) = w.id {
        parts.push(format!("EventID={id}"));
    }
    // A quotation mark would end the text; no source has one.
    if !w.source.is_empty() && !w.source.contains(['\'', '"']) {
        parts.push(format!("Provider[@Name='{}']", w.source));
    }
    if let Some(h) = w.hours {
        parts.push(format!("TimeCreated[timediff(@SystemTime) <= {}]", u64::from(h) * 3_600_000));
    }
    if let Some((from, to)) = &w.between {
        let ok = |t: &str| t.chars().all(|c| c.is_ascii_digit() || matches!(c, '-' | ':' | '.' | 'T' | 'Z'));
        if ok(from) && ok(to) {
            parts.push(format!("TimeCreated[@SystemTime >= '{from}' and @SystemTime <= '{to}']"));
        }
    }
    if parts.is_empty() { "*".into() } else { format!("*[System[{}]]", parts.join(" and ")) }
}

struct Handle(EVT_HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: opened by Windows for us, closed once.
        let _ = unsafe { EvtClose(self.0) };
    }
}

/// The names of all logs, the usual four first.
pub fn logs() -> Vec<String> {
    let mut out = Vec::new();
    // SAFETY: the buffer and its length belong together.
    unsafe {
        let Ok(all) = EvtOpenChannelEnum(None, 0).map(Handle) else { return out };
        let mut buf = vec![0u16; 512];
        let mut n = 0;
        while out.len() < 4096 && EvtNextChannelPath(all.0, Some(&mut buf), &mut n).is_ok() {
            out.push(String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1).min(buf.len())]));
        }
    }
    const FIRST: [&str; 4] = ["System", "Application", "Security", "Setup"];
    let rank = |s: &str| FIRST.iter().position(|f| *f == s).unwrap_or(FIRST.len());
    out.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.to_lowercase().cmp(&b.to_lowercase())));
    out
}

/// The newest events of a log first. An error is said in plain words.
pub fn read(log: &str, wish: &Wish, most: usize, goes_on: &dyn Fn() -> bool) -> Result<Vec<Event>, String> {
    let (l, q) = (to_wide_z(log), to_wide_z(&question(wish)));
    let flags = EvtQueryChannelPath.0 | EvtQueryReverseDirection.0;
    // SAFETY: both texts end with a zero and live for the call.
    let set = unsafe { EvtQuery(None, pcw(&l), pcw(&q), flags) }.map(Handle).map_err(|e| match e.code().0 as u32 {
        0x8007_0005 => "This log can only be read as administrator".to_string(),
        0x8007_3A9F | 0x8007_3A98 => "This log is not there or is switched off".to_string(),
        c => format!("This log can't be read (0x{c:08X})"),
    })?;
    let mut out = Vec::new();
    let mut speakers = std::collections::HashMap::new();
    while out.len() < most && goes_on() {
        let mut some = [0isize; 32];
        let mut n = 0;
        // SAFETY: Windows is told by the slice how many there is room for.
        if unsafe { EvtNext(set.0, &mut some, 2_000, 0, &mut n) }.is_err() {
            break;
        }
        for h in some.iter().take(n as usize).map(|h| Handle(EVT_HANDLE(*h))) {
            let Some(mut e) = xml(h.0).and_then(|x| parse(&x)) else { continue };
            let by = speakers.entry(e.source.clone()).or_insert_with(|| {
                let s = to_wide_z(&e.source);
                // SAFETY: the text ends with a zero and lives for the call.
                unsafe { EvtOpenPublisherMetadata(None, pcw(&s), PCWSTR::null(), 0, 0) }.ok().map(Handle)
            });
            if let Some(m) = by.as_ref().and_then(|m| message(m.0, h.0)) {
                e.message = m;
            }
            out.push(e);
        }
    }
    Ok(out)
}

fn xml(h: EVT_HANDLE) -> Option<String> {
    let mut buf = vec![0u16; 4096];
    loop {
        let (mut used, mut parts) = (0u32, 0u32);
        // SAFETY: the size is given in bytes and matches the buffer.
        let r = unsafe { EvtRender(None, h, EvtRenderEventXml.0, (buf.len() * 2) as u32, Some(buf.as_mut_ptr().cast()), &mut used, &mut parts) };
        if r.is_ok() {
            return Some(String::from_utf16_lossy(&buf[..(used as usize / 2).saturating_sub(1).min(buf.len())]));
        }
        if used as usize <= buf.len() * 2 || used > 4 << 20 {
            return None;
        }
        buf.resize(used as usize / 2 + 1, 0);
    }
}

fn message(by: EVT_HANDLE, h: EVT_HANDLE) -> Option<String> {
    let mut buf = vec![0u16; 2048];
    loop {
        let mut used = 0;
        // SAFETY: the buffer is given as a slice.
        let r = unsafe { EvtFormatMessage(Some(by), Some(h), 0, None, EvtFormatMessageEvent.0, Some(&mut buf), &mut used) };
        if r.is_ok() {
            let s = String::from_utf16_lossy(&buf[..(used as usize).saturating_sub(1).min(buf.len())]);
            return Some(s.trim().to_string()).filter(|s| !s.is_empty());
        }
        if used as usize <= buf.len() || used > 1 << 20 {
            return None;
        }
        buf.resize(used as usize + 1, 0);
    }
}

fn plain(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// The text between `<tag ...>` and `</tag>`.
fn inside<'a>(x: &'a str, tag: &str) -> Option<&'a str> {
    let at = x.match_indices(&format!("<{tag}")).map(|m| m.0 + 1 + tag.len()).find(|i| x[*i..].starts_with([' ', '>']))?;
    let from = at + x[at..].find('>')? + 1;
    x[from..].find(&format!("</{tag}>")).map(|n| &x[from..from + n])
}

/// The value of `name='...'` in the first `<tag ...>`.
fn value<'a>(x: &'a str, tag: &str, name: &str) -> Option<&'a str> {
    let from = x.find(&format!("<{tag} "))?;
    let head = &x[from..from + x[from..].find('>')?];
    let at = head.find(&format!("{name}="))? + name.len() + 1;
    let quote = head[at..].chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    head[at + 1..].split(quote).next()
}

/// An event from the way Windows writes it down. Without a message of its own it shows what was noted with it.
pub fn parse(x: &str) -> Option<Event> {
    let noted: Vec<String> = x.split("<Data").skip(1).filter_map(|d| {
        let from = d.find('>')?;
        if d[..from].ends_with('/') {
            return None;
        }
        let v = plain(d[from + 1..].split("</Data>").next()?);
        let name = d[..from].split_once("Name=").map(|n| n.1.trim_matches(['\'', '"']).to_string());
        Some(match name { Some(n) if !n.is_empty() => format!("{n}: {v}"), _ => v })
    }).collect();
    Some(Event {
        level: Level::of(inside(x, "Level").and_then(|l| l.parse().ok()).unwrap_or(4)),
        id: inside(x, "EventID")?.trim().parse().ok()?,
        source: plain(value(x, "Provider", "Name")?),
        log: plain(inside(x, "Channel").unwrap_or("")),
        time: value(x, "TimeCreated", "SystemTime")?.to_string(),
        number: inside(x, "EventRecordID").and_then(|n| n.parse().ok()).unwrap_or(0),
        message: noted.join("\n"),
    })
}

/// The same event many times in a row of days is one line: the newest, and how often it happened.
pub fn together(all: &[Event]) -> Vec<(Event, usize)> {
    let mut out: Vec<(Event, usize)> = Vec::new();
    let mut at = std::collections::HashMap::new();
    for e in all {
        match at.get(&(e.source.clone(), e.id, e.level)) {
            Some(i) => {
                let row: &mut (Event, usize) = &mut out[*i];
                row.1 += 1;
            }
            None => {
                at.insert((e.source.clone(), e.id, e.level), out.len());
                out.push((e.clone(), 1));
            }
        }
    }
    out
}

/// Seconds since 1970 of a time as Windows writes it.
pub fn seconds(time: &str) -> Option<i64> {
    let n = |a: usize, b: usize| time.get(a..b)?.parse::<i64>().ok();
    let (y, m, d, h, min, s) = (n(0, 4)?, n(5, 7)?, n(8, 10)?, n(11, 13)?, n(14, 16)?, n(17, 19)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Days since 1970, counted in years that begin in March.
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y.div_euclid(400);
    let of_era = y.rem_euclid(400);
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + (153 * m + 2) / 5 + d - 1 - 719_468;
    Some(days * 86_400 + h * 3_600 + min * 60 + s)
}

pub fn written(seconds: i64) -> String {
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z", rest / 3_600, rest / 60 % 60, rest % 60)
}

/// What the important logs have within `minutes` before and after a moment, in the order it happened.
pub fn around(time: &str, minutes: i64, goes_on: &dyn Fn() -> bool) -> Vec<Event> {
    const LOGS: [&str; 5] = [
        "System",
        "Application",
        "Microsoft-Windows-Kernel-Power/Thermal-Operational",
        "Microsoft-Windows-DriverFrameworks-UserMode/Operational",
        "Microsoft-Windows-Diagnostics-Performance/Operational",
    ];
    let Some(at) = seconds(time) else { return Vec::new() };
    let wish = Wish { between: Some((written(at - minutes * 60), written(at + minutes * 60))), ..Default::default() };
    let mut out: Vec<Event> = LOGS.iter().filter_map(|l| read(l, &wish, 400, goes_on).ok()).flatten().collect();
    out.sort_by(|a, b| a.time.cmp(&b.time).then(a.number.cmp(&b.number)));
    out
}

