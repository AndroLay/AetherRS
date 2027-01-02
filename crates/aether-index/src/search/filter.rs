//! One filter of a search: `ext:pdf`, `size:>10mb`, `in:photos`, `modified:today` and the like.

use std::collections::HashSet;
use std::path::Path;

use super::kind::CatFilter;
use super::word::Word;
use crate::pcindex::now;

/// What a list of files already knows about one of them.
#[derive(Clone, Copy, Default)]
pub struct About {
    pub is_dir: bool,
    pub size: u64,
    /// When it last changed, in minutes since 1601. None: the disk has to be asked.
    pub changed: Option<u32>,
}

/// A filter, or the opposite of one (`-ext:pdf`).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Filter {
    pub not: bool,
    pub want: Want,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Want {
    /// One of these endings, without the dot.
    Ext(Vec<String>),
    File,
    Kind(CatFilter),
    /// Bytes, both ends included. Folders have no size and never fit.
    Size(u64, u64),
    /// In a folder with this in its path.
    Folder(Word),
    /// In the name or in the path. For words with signs that make them no plain word.
    Text(Word),
    /// One of these paths, in small letters.
    Tagged(HashSet<String>),
    /// Changed (or made) at most this many seconds ago.
    Age { made: bool, secs: u64 },
    /// Changed (or made) within `[from, to]` in minutes since 1601-01-01 UTC.
    DateRange { made: bool, from: u32, to: u32 },
    Hidden(bool),
    /// All of these words are in the text of the file.
    Content(Vec<Word>),
    /// A value that means nothing.
    Nothing,
}

/// How much work a filter is. They are asked in this order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum Cost {
    /// The name and the size are enough.
    Name,
    /// The path of the folder is needed.
    Path,
    /// Windows has to be asked about the file.
    Disk,
    /// The file has to be read.
    Read,
}

impl Want {
    /// `text` without the minus sign, in small letters.
    pub fn parse(text: &str) -> Want {
        let value = |names: &[&str]| names.iter().find_map(|n| text.strip_prefix(n));
        let word = |t: &str, want: fn(Word) -> Want| Some(Word::new(t)).filter(|w| !w.as_str().is_empty()).map_or(Want::Nothing, want);
        if let Some(v) = value(&["*.", "ext:"]) {
            let ends: Vec<String> =
                v.trim_start_matches('.').split(',').filter(|e| !e.is_empty()).map(|e| e.trim_start_matches('.').to_string()).collect();
            if ends.is_empty() { Want::Nothing } else { Want::Ext(ends) }
        } else if let Some(v) = value(&["folder:", "in:"]) {
            word(v, Want::Folder)
        } else if let Some(v) = value(&["type:", "is:", "kind:"]) {
            kind(v)
        } else if let Some(v) = value(&["size:"]) {
            size(v).map_or(Want::Nothing, |(from, to)| Want::Size(from, to))
        } else if let Some(v) = value(&["modified:", "date:"]) {
            parse_date_filter(v, false)
        } else if let Some(v) = value(&["created:"]) {
            parse_date_filter(v, true)
        } else if let Some(v) = value(&["content:"]) {
            Some(v.trim()).filter(|v| !v.is_empty()).map_or(Want::Nothing, |v| Want::Content(vec![Word::new(v)]))
        } else {
            word(text, Want::Text)
        }
    }
}

impl Filter {
    pub fn cost(&self) -> Cost {
        match self.want {
            Want::Ext(_) | Want::File | Want::Kind(_) | Want::Size(..) | Want::Nothing => Cost::Name,
            Want::Folder(_) | Want::Text(_) | Want::Tagged(_) => Cost::Path,
            Want::Age { .. } | Want::DateRange { .. } | Want::Hidden(_) => Cost::Disk,
            Want::Content(_) => Cost::Read,
        }
    }

    /// Can it be answered from the list alone, although most files need the disk for it?
    pub fn is_known(&self, about: &About) -> bool {
        matches!(self.want, Want::Age { made: false, .. } | Want::DateRange { made: false, .. }) && about.changed.is_some()
    }

    /// `dir` is only looked at from `Cost::Path` on. None: the file was being read when it got too late.
    pub fn fits(&self, name: &str, dir: &str, about: &About, late: &dyn Fn() -> bool) -> Option<bool> {
        let (is_dir, size) = (about.is_dir, about.size);
        let path = || Path::new(dir).join(name);
        let fits = match &self.want {
            Want::Ext(ends) => name.rsplit_once('.').is_some_and(|(_, end)| ends.iter().any(|e| end.eq_ignore_ascii_case(e))),
            Want::File => !is_dir,
            Want::Kind(kind) => kind.matches(name, is_dir),
            Want::Size(from, to) => !is_dir && (*from..=*to).contains(&size),
            Want::Folder(part) => part.is_in(dir),
            Want::Text(part) => part.is_in(name) || part.is_in(dir),
            Want::Tagged(paths) => paths.contains(&path().to_string_lossy().to_ascii_lowercase()),
            Want::Age { made, secs } => match about.changed.filter(|_| !made) {
                // A time in the future counts as now.
                Some(changed) => u64::from(now().saturating_sub(changed)) * 60 <= *secs,
                None => is_younger(&path(), *made, *secs),
            },
            Want::DateRange { made, from, to } => match about.changed.filter(|_| !made) {
                Some(changed) => (*from..=*to).contains(&changed),
                None => file_minutes_1601(&path(), *made).is_some_and(|m| (*from..=*to).contains(&m)),
            },
            Want::Hidden(want) => is_hidden(&path()) == *want,
            Want::Content(words) => !is_dir && crate::content::file_has(&path(), words, late)?,
            Want::Nothing => false,
        };
        Some(self.not != fits)
    }
}

fn kind(value: &str) -> Want {
    Want::Kind(match value {
        "file" => return Want::File,
        "folder" | "dir" => CatFilter::Folders,
        "picture" | "pictures" | "photo" | "image" => CatFilter::Pictures,
        "video" | "videos" => CatFilter::Videos,
        "music" | "audio" => CatFilter::Audio,
        "document" | "documents" | "doc" | "docs" => CatFilter::Docs,
        "archive" | "archives" | "zip" => CatFilter::Archives,
        "code" | "source" => CatFilter::Code,
        "app" | "apps" | "program" => CatFilter::Apps,
        "media" => CatFilter::Media,
        _ => return Want::Nothing,
    })
}

/// Seconds.
fn age(value: &str) -> Option<u64> {
    let days = match value {
        "today" | "1d" => 1,
        "yesterday" | "2d" => 2,
        "week" | "this week" | "this_week" | "7d" => 7,
        "month" | "this month" | "this_month" | "30d" => 30,
        "year" | "this year" | "this_year" | "365d" => 365,
        _ => return None,
    };
    Some(days * 86_400)
}

/// Minutes since 1601-01-01 00:00 UTC for `(year, month, day)` (`1601..=9999`, `1..=12`, `1..=31`).
fn ymd_to_minutes_1601(y: i64, m: i64, d: i64) -> Option<u32> {
    if !(1601..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let days_from_civil = |yr: i64, mo: i64, da: i64| -> i64 {
        let yr = yr - i64::from(mo <= 2);
        let era = yr.div_euclid(400);
        let yoe = yr.rem_euclid(400);
        let doy = (153 * (mo + if mo > 2 { -3 } else { 9 }) + 2) / 5 + da - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    };
    // 1601-01-01 is 134_774 days before 1970-01-01.
    let days_since_1601 = days_from_civil(y, m, d) + 134_774;
    u32::try_from(days_since_1601.checked_mul(1440)?).ok()
}

/// Parse `YYYY-MM-DD`, `YYYY/MM/DD`, or `DD/MM/YYYY` / `DD-MM-YYYY` into `(start_of_day_min, end_of_day_min)`.
fn parse_day_bounds(text: &str) -> Option<(u32, u32)> {
    let t = text.trim();
    let sep = if t.contains('-') { '-' } else if t.contains('/') { '/' } else { return None };
    let mut parts = t.split(sep);
    let (a, b, c) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let (y, m, d) = if a.len() == 4 {
        (a.parse::<i64>().ok()?, b.parse::<i64>().ok()?, c.parse::<i64>().ok()?)
    } else if c.len() == 4 {
        (c.parse::<i64>().ok()?, b.parse::<i64>().ok()?, a.parse::<i64>().ok()?)
    } else {
        return None;
    };
    let start = ymd_to_minutes_1601(y, m, d)?;
    Some((start, start.saturating_add(1439)))
}

fn parse_date_filter(v: &str, made: bool) -> Want {
    let v = v.trim();
    if let Some(secs) = age(v) {
        return Want::Age { made, secs };
    }
    let range = if let Some((a, b)) = v.split_once("..") {
        let from = if a.trim().is_empty() { Some(0) } else { parse_day_bounds(a).map(|(s, _)| s) };
        let to = if b.trim().is_empty() { Some(u32::MAX) } else { parse_day_bounds(b).map(|(_, e)| e) };
        from.zip(to)
    } else if let Some(rest) = v.strip_prefix(">=") {
        parse_day_bounds(rest).map(|(s, _)| (s, u32::MAX))
    } else if let Some(rest) = v.strip_prefix("<=") {
        parse_day_bounds(rest).map(|(_, e)| (0, e))
    } else if let Some(rest) = v.strip_prefix('>') {
        parse_day_bounds(rest).map(|(_, e)| (e.saturating_add(1), u32::MAX))
    } else if let Some(rest) = v.strip_prefix('<') {
        parse_day_bounds(rest).and_then(|(s, _)| Some((0, s.checked_sub(1)?)))
    } else {
        parse_day_bounds(v)
    };
    range.map_or(Want::Nothing, |(from, to)| Want::DateRange { made, from, to })
}

/// "10mb", "1.5mb", "1,5mb", "500kb", "2gb", "1024b" or "4096" as bytes.
fn bytes(text: &str) -> Option<u64> {
    let text = text.trim();
    let ends = [("gb", 30), ("g", 30), ("mb", 20), ("m", 20), ("kb", 10), ("k", 10), ("b", 0), ("", 0)];
    let (number, shift) = ends.iter().find_map(|(end, shift)| Some((text.strip_suffix(end)?, shift)))?;
    let num = number.trim();
    if num.is_empty() {
        return None;
    }
    if !num.contains(['.', ',']) {
        return num.parse::<u64>().ok()?.checked_mul(1 << shift);
    }
    let normalized = num.replace(',', ".");
    if normalized.bytes().filter(|&b| b == b'.').count() > 1 {
        return None;
    }
    let v = normalized.parse::<f64>().ok()?;
    if !v.is_finite() || v < 0.0 {
        return None;
    }
    let scaled = v * ((1u64 << shift) as f64);
    if !scaled.is_finite() || scaled > u64::MAX as f64 {
        return None;
    }
    Some(scaled.round() as u64)
}

/// `>10mb`, `<=2gb`, `1mb..5mb`, `..5mb` or an exact size, as the smallest and the largest that fit.
fn size(text: &str) -> Option<(u64, u64)> {
    let end = |t: &str, open: u64| if t.trim().is_empty() { Some(open) } else { bytes(t) };
    if let Some((from, to)) = text.split_once("..") {
        Some((end(from, 0)?, end(to, u64::MAX)?))
    } else if let Some(v) = text.strip_prefix(">=") {
        Some((bytes(v)?, u64::MAX))
    } else if let Some(v) = text.strip_prefix("<=") {
        Some((0, bytes(v)?))
    } else if let Some(v) = text.strip_prefix('>') {
        Some((bytes(v)?.checked_add(1)?, u64::MAX))
    } else if let Some(v) = text.strip_prefix('<') {
        Some((0, bytes(v)?.checked_sub(1)?))
    } else {
        bytes(text).map(|v| (v, v))
    }
}

fn file_minutes_1601(path: &Path, made: bool) -> Option<u32> {
    let about = std::fs::metadata(path).ok()?;
    let when = (if made { about.created() } else { about.modified() }).ok()?;
    // 1970-01-01 is 11_644_473_600 seconds after 1601-01-01.
    let unix_secs = when.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    u32::try_from((unix_secs + 11_644_473_600) / 60).ok()
}

fn is_younger(path: &Path, made: bool, secs: u64) -> bool {
    let Ok(about) = std::fs::metadata(path) else { return false };
    let Ok(when) = (if made { about.created() } else { about.modified() }) else { return false };
    // A time in the future counts as now.
    std::time::SystemTime::now().duration_since(when).map_or(true, |age| age.as_secs() <= secs)
}

fn is_hidden(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    std::fs::metadata(path).is_ok_and(|m| m.file_attributes() & 0x2 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_become_a_range() {
        const MB: u64 = 1 << 20;
        for (text, want) in [
            (">10mb", Some((10 * MB + 1, u64::MAX))),
            (">1.5mb", Some((1_572_865, u64::MAX))),
            (">1,5mb", Some((1_572_865, u64::MAX))),
            (">=10m", Some((10 * MB, u64::MAX))),
            ("<500kb", Some((0, 500 * 1024 - 1))),
            ("<=2gb", Some((0, 2 << 30))),
            ("1mb..5mb", Some((MB, 5 * MB))),
            ("..5mb", Some((0, 5 * MB))),
            ("1mb..", Some((MB, u64::MAX))),
            ("4096", Some((4096, 4096))),
            ("12 b", Some((12, 12))),
            ("<0", None),
            (">many", None),
            ("", None),
            ("99999999999gb", None),
        ] {
            assert_eq!(size(text), want, "{text}");
        }
    }

    #[test]
    fn a_known_date_is_not_asked_for() {
        let filter = Filter { not: false, want: Want::parse("modified:today") };
        let fits = |changed| filter.fits("not there.txt", r"C:\nowhere", &About { changed, ..Default::default() }, &|| false).unwrap();
        assert!(fits(Some(now())) && fits(Some(now() + 90)) && fits(Some(now() - 23 * 60)));
        assert!(!fits(Some(now() - 25 * 60)));
        assert!(!fits(None), "there is no such file on the disk");
        assert!(!Filter { not: false, want: Want::parse("created:today") }.is_known(&About { changed: Some(1), ..Default::default() }));
        let iso = Filter { not: false, want: Want::parse("date:>2026-01-01") };
        let dmy = Filter { not: false, want: Want::parse("date:>01/01/2026") };
        assert_eq!(iso.want, dmy.want);
        assert!(iso.is_known(&About { changed: Some(1), ..Default::default() }));
        let jan1 = ymd_to_minutes_1601(2026, 1, 1).unwrap();
        let jan2 = ymd_to_minutes_1601(2026, 1, 2).unwrap();
        assert!(!iso.fits("a.txt", r"C:\x", &About { changed: Some(jan1), ..Default::default() }, &|| false).unwrap());
        assert!(iso.fits("a.txt", r"C:\x", &About { changed: Some(jan2), ..Default::default() }, &|| false).unwrap());
    }

    #[test]
    fn a_value_that_means_nothing_fits_nothing() {
        for text in ["ext:", "*.", "in:", "type:spoon", "size:>many", "modified:soon", "created:", "content:"] {
            assert_eq!(Want::parse(text), Want::Nothing, "{text}");
        }
        assert_eq!(Want::parse("ext:.jpg,png"), Want::Ext(vec!["jpg".into(), "png".into()]));
        assert_eq!(Want::parse("in:Éte"), Want::Folder(Word::new("ete")));
        assert_eq!(Want::parse(r"c:\users"), Want::Text(Word::new(r"c:\users")));
    }
}
