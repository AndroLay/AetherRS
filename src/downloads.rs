//! Downloads of any browser, recognised by the unfinished files they keep in the Downloads folder.
//! Only names and sizes are looked at. No Windows calls here: `shell::downloads` feeds it.

use std::collections::HashMap;

/// Endings of unfinished files: Chrome and Edge, Firefox and Zen, Opera, Free Download Manager, torrents.
const UNFINISHED: [&str; 7] = ["crdownload", "part", "partial", "opdownload", "fdmdownload", "!ut", "!qb"];
/// Not growing for this long: shown as paused.
const QUIET_MS: u64 = 8_000;
/// Not growing for this long: forgotten until it grows again.
const FORGET_MS: u64 = 10 * 60_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// Name to show; empty while the browser has not given it one.
    Started(String),
    /// Name of the finished file in the folder.
    Finished(String),
    /// Cancelled: the unfinished file is gone and nothing took its place.
    Stopped,
}

#[derive(Clone, Debug)]
struct Live {
    file: String,
    name: String,
    size: u64,
    grew: u64,
    looked: u64,
    speed: f64,
}

/// All running downloads together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Now {
    pub count: usize,
    /// Of the newest one.
    pub name: String,
    pub file: String,
    pub size: u64,
    pub speed: f64,
    pub paused: bool,
}

#[derive(Default)]
pub struct Tracker {
    live: Vec<Live>,
    seen: HashMap<String, u64>,
    started: bool,
}

fn ending(name: &str) -> &str {
    name.rsplit_once('.').map_or("", |(_, e)| e)
}

pub fn unfinished(name: &str) -> bool {
    UNFINISHED.iter().any(|e| ending(name).eq_ignore_ascii_case(e))
}

/// The name a person knows. Firefox writes `report.Xy12Ab34.pdf.part` next to an empty `report.pdf`.
fn shown_name(file: &str, list: &[Entry]) -> String {
    let base = file.rsplit_once('.').map_or(file, |(b, _)| b);
    let common = |a: &str| a.chars().zip(base.chars()).take_while(|(x, y)| x == y).count();
    let empty = list.iter().filter(|e| e.size == 0 && !unfinished(&e.name) && ending(&e.name).eq_ignore_ascii_case(ending(base)));
    if let Some(e) = empty.max_by_key(|e| common(&e.name)) {
        return e.name.clone();
    }
    // Chrome before the person chose where to save.
    if base.rsplit_once(' ').is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) && !base.contains('.') {
        return String::new();
    }
    base.to_string()
}

impl Tracker {
    /// Compare the folder with the last look.
    pub fn look(&mut self, list: &[Entry], now: u64) -> Vec<News> {
        let mut news = Vec::new();
        let size_of = |n: &str| list.iter().find(|e| e.name == n).map(|e| e.size);
        let is_new = |seen: &HashMap<String, u64>, e: &Entry| seen.get(&e.name).is_none_or(|&s| s == 0 && e.size > 0);
        let mut taken: Vec<String> = Vec::new();
        for l in std::mem::take(&mut self.live) {
            let mut l = l;
            let size = match size_of(&l.file) {
                Some(s) => s,
                None => {
                    let fits = |e: &&Entry| e.size >= l.size && is_new(&self.seen, e) && !taken.contains(&e.name);
                    // The browser only renamed it: still running.
                    if let Some(e) = list.iter().filter(fits).find(|e| unfinished(&e.name) && ending(&e.name) == ending(&l.file)) {
                        l.file = e.name.clone();
                        l.name = shown_name(&e.name, list);
                        taken.push(e.name.clone());
                        e.size
                    } else {
                        let done = |e: &&Entry| fits(e) && !unfinished(&e.name) && e.size > 0;
                        let hit = list.iter().filter(done).find(|e| e.name == l.name).or_else(|| list.iter().find(done));
                        news.push(match hit {
                            Some(e) => {
                                taken.push(e.name.clone());
                                News::Finished(e.name.clone())
                            }
                            None => News::Stopped,
                        });
                        continue;
                    }
                }
            };
            let dt = now.saturating_sub(l.looked) as f64 / 1000.0;
            if dt >= 0.5 {
                let v = size.saturating_sub(l.size) as f64 / dt;
                l.speed = if l.speed == 0.0 { v } else { l.speed * 0.7 + v * 0.3 };
                if size > l.size {
                    l.grew = now;
                }
                (l.size, l.looked) = (size, now);
            }
            if l.name.is_empty() {
                l.name = shown_name(&l.file, list);
            }
            if now.saturating_sub(l.grew) < FORGET_MS {
                self.live.push(l);
            }
        }
        for e in list.iter().filter(|e| unfinished(&e.name)) {
            if taken.contains(&e.name) || self.live.iter().any(|l| l.file == e.name) {
                continue;
            }
            // Leftovers from earlier are only downloads again once they grow.
            let fresh = match self.seen.get(&e.name) {
                None => self.started,
                Some(&old) => e.size > old,
            };
            if fresh {
                let name = shown_name(&e.name, list);
                news.push(News::Started(name.clone()));
                self.live.push(Live { file: e.name.clone(), name, size: e.size, grew: now, looked: now, speed: 0.0 });
            }
        }
        self.seen = list.iter().map(|e| (e.name.clone(), e.size)).collect();
        self.started = true;
        news
    }

    pub fn now(&self, now: u64) -> Option<Now> {
        let l = self.live.last()?;
        Some(Now {
            count: self.live.len(),
            name: l.name.clone(),
            file: l.file.clone(),
            size: self.live.iter().map(|l| l.size).sum(),
            speed: self.live.iter().filter(|l| now.saturating_sub(l.grew) < QUIET_MS).map(|l| l.speed).sum(),
            paused: self.live.iter().all(|l| now.saturating_sub(l.grew) >= QUIET_MS),
        })
    }
}

/// One game of Steam, from its `appmanifest_*.acf`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    pub id: u32,
    pub name: String,
    /// Fully installed and nothing to do.
    pub ready: bool,
    pub total: u64,
    pub done: u64,
}

/// `"key"   "value"` lines of Steam's text files.
fn pairs(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines().filter_map(|l| {
        let mut q = l.trim().strip_prefix('"')?.splitn(2, '"');
        let key = q.next()?;
        Some((key, q.next()?.trim().strip_prefix('"')?.strip_suffix('"')?))
    })
}

pub fn game(text: &str) -> Option<Game> {
    let get = |k: &str| pairs(text).find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v);
    let num = |k: &str| get(k).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    Some(Game {
        id: get("appid")?.parse().ok()?,
        name: get("name")?.replace("\\\"", "\""),
        ready: num("StateFlags") == 4,
        total: num("BytesToDownload"),
        done: num("BytesDownloaded"),
    })
}

/// Folders of all Steam libraries, from `libraryfolders.vdf`.
pub fn libraries(text: &str) -> Vec<String> {
    pairs(text).filter(|(k, _)| *k == "path").map(|(_, v)| v.replace("\\\\", "\\")).collect()
}

/// Follows Steam's downloads. Like `Tracker`: what stood still since before is no download.
#[derive(Default)]
pub struct Games {
    live: Option<(Game, u64, f64)>, // game, time it last grew, bytes per second
    seen: HashMap<u32, u64>,
    started: bool,
}

impl Games {
    pub fn look(&mut self, list: &[Game], now: u64) -> Vec<News> {
        let mut news = Vec::new();
        if let Some((old, grew, speed)) = self.live.take() {
            match list.iter().find(|g| g.id == old.id) {
                Some(g) if g.ready => news.push(News::Finished(g.name.clone())),
                Some(g) => {
                    let (mut grew, mut speed) = (grew, speed);
                    if g.done > old.done {
                        // Steam writes its numbers in steps, so the time since the last step counts.
                        let v = (g.done - old.done) as f64 / (now.saturating_sub(grew).max(500) as f64 / 1000.0);
                        speed = if speed == 0.0 { v } else { speed * 0.5 + v * 0.5 };
                        grew = now;
                    }
                    if now.saturating_sub(grew) < FORGET_MS {
                        self.live = Some((g.clone(), grew, speed));
                    }
                }
                None => news.push(News::Stopped),
            }
        }
        if self.live.is_none() {
            // A new game, or one whose numbers moved.
            let moved = |g: &&Game| !g.ready && g.done < g.total && self.seen.get(&g.id).map_or(self.started, |&d| g.done != d);
            if let Some(g) = list.iter().find(moved) {
                news.push(News::Started(g.name.clone()));
                self.live = Some((g.clone(), now, 0.0));
            }
        }
        self.seen = list.iter().map(|g| (g.id, g.done)).collect();
        self.started = true;
        news
    }

    /// The running download and its part.
    pub fn now(&self, now: u64) -> Option<(Game, Now, f32)> {
        let (g, grew, speed) = self.live.clone()?;
        let paused = now.saturating_sub(grew) >= QUIET_MS * 4;
        let part = if g.total > 0 { (g.done as f64 / g.total as f64).min(1.0) as f32 } else { 0.0 };
        let n = Now { count: 1, name: g.name.clone(), file: String::new(), size: g.done, speed: if paused { 0.0 } else { speed }, paused };
        Some((g, n, part))
    }
}

/// `24.1 MB`
pub fn amount(bytes: f64) -> String {
    let (mut v, mut u) = (bytes.max(0.0) / 1024.0, 0);
    while v >= 999.5 && u < 3 {
        v /= 1024.0;
        u += 1;
    }
    let unit = ["KB", "MB", "GB", "TB"][u];
    if v >= 100.0 || u == 0 { format!("{v:.0} {unit}") } else { format!("{v:.1} {unit}") }
}

/// The line under the name: `24.1 MB / 96.0 MB · 3.2 MB/s · 0:22`. The total comes from the browser's percentage.
pub fn line(n: &Now, part: Option<f32>) -> String {
    let mut s = amount(n.size as f64);
    let total = part.filter(|p| n.count == 1 && *p > 0.02).map(|p| n.size as f64 / p as f64);
    if let Some(t) = total {
        s = format!("{s} / {}", amount(t));
    }
    if n.speed >= 1024.0 {
        s += &format!(" \u{00B7} {}/s", amount(n.speed));
        if let Some(t) = total {
            let left = ((t - n.size as f64) / n.speed).max(0.0) as u64;
            if left < 24 * 3600 {
                s += &if left >= 3600 {
                    format!(" \u{00B7} {}:{:02}:{:02}", left / 3600, left / 60 % 60, left % 60)
                } else {
                    format!(" \u{00B7} {}:{:02}", left / 60, left % 60)
                };
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(v: &[(&str, u64)]) -> Vec<Entry> {
        v.iter().map(|(n, s)| Entry { name: n.to_string(), size: *s }).collect()
    }

    #[test]
    fn chrome_from_start_to_finish() {
        let mut t = Tracker::default();
        assert!(t.look(&l(&[("old.pdf", 5)]), 0).is_empty());
        assert_eq!(t.look(&l(&[("old.pdf", 5), ("Unconfirmed 4711.crdownload", 0)]), 1000), [News::Started(String::new())]);
        // Renamed once the place is chosen: still the same download.
        assert!(t.look(&l(&[("old.pdf", 5), ("game.zip.crdownload", 2_000_000)]), 2000).is_empty());
        let n = t.now(2000).unwrap();
        assert_eq!((n.count, n.name.as_str(), n.size, n.paused), (1, "game.zip", 2_000_000, false));
        assert_eq!(n.speed, 2_000_000.0);
        assert_eq!(t.look(&l(&[("old.pdf", 5), ("game.zip", 3_000_000)]), 3000), [News::Finished("game.zip".into())]);
        assert_eq!(t.now(3000), None);
    }

    #[test]
    fn firefox_keeps_an_empty_file_with_the_real_name() {
        let mut t = Tracker::default();
        t.look(&[], 0);
        let a = l(&[("notes.txt", 0), ("report.pdf", 0), ("report.Xy12Ab34.pdf.part", 10)]);
        assert_eq!(t.look(&a, 1000), [News::Started("report.pdf".into())]);
        assert_eq!(t.look(&l(&[("notes.txt", 0), ("report.pdf", 900)]), 2000), [News::Finished("report.pdf".into())]);
    }

    #[test]
    fn cancelled_paused_and_leftovers() {
        let mut t = Tracker::default();
        // Left over from last week: not a download.
        assert!(t.look(&l(&[("film.mkv.fdmdownload", 500)]), 0).is_empty());
        assert_eq!(t.now(0), None);
        // It grows: resumed.
        assert_eq!(t.look(&l(&[("film.mkv.fdmdownload", 600)]), 1000), [News::Started("film.mkv".into())]);
        t.look(&l(&[("film.mkv.fdmdownload", 600)]), 5000);
        assert!(!t.now(5000).unwrap().paused);
        t.look(&l(&[("film.mkv.fdmdownload", 600)]), 10_000);
        assert!(t.now(10_000).unwrap().paused);
        // Cancelled while an unrelated older file stays.
        assert_eq!(t.look(&l(&[("a.pdf", 0)]), 11_000), [News::Stopped]);
    }

    #[test]
    fn two_at_once_and_one_ends() {
        let mut t = Tracker::default();
        t.look(&[], 0);
        t.look(&l(&[("a.zip.crdownload", 100), ("b.zip.crdownload", 50)]), 1000);
        assert_eq!(t.now(1000).unwrap().count, 2);
        assert_eq!(t.look(&l(&[("a.zip", 200), ("b.zip.crdownload", 90)]), 2000), [News::Finished("a.zip".into())]);
        assert_eq!(t.now(2000).unwrap().name, "b.zip");
    }

    #[test]
    fn steam_from_start_to_finish() {
        let acf = |flags: u32, done: u64| format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"77\"\n\t\"name\"\t\t\"Star \u{2013} Game\"\n\t\"StateFlags\"\t\t\"{flags}\"\n\t\"BytesToDownload\"\t\t\"1000\"\n\t\"BytesDownloaded\"\t\t\"{done}\"\n}}");
        let g = |f, d| vec![game(&acf(f, d)).unwrap()];
        assert_eq!(g(4, 1000)[0], Game { id: 77, name: "Star \u{2013} Game".into(), ready: true, total: 1000, done: 1000 });
        let mut t = Games::default();
        // Paused since last week: nothing to show until it moves.
        assert!(t.look(&g(1026, 100), 0).is_empty());
        assert!(t.now(0).is_none());
        assert_eq!(t.look(&g(1026, 200), 1000), [News::Started("Star \u{2013} Game".into())]);
        t.look(&g(1026, 600), 3000);
        let (_, n, part) = t.now(3000).unwrap();
        assert_eq!((n.size, n.speed, part), (600, 200.0, 0.6));
        assert!(t.now(60_000).unwrap().1.paused);
        assert_eq!(t.look(&g(4, 1000), 61_000), [News::Finished("Star \u{2013} Game".into())]);
        assert!(t.now(61_000).is_none());
        // Installed games and a finished update are quiet.
        assert!(t.look(&g(4, 1000), 62_000).is_empty());
        assert_eq!(libraries("\t\"0\"\n\t\t\"path\"\t\t\"D:\\\\Steam Games\"\n"), ["D:\\Steam Games"]);
    }

    #[test]
    fn the_line_under_the_name() {
        let mut n = Now { count: 1, size: 24 << 20, speed: (4 << 20) as f64, ..Now::default() };
        assert_eq!(line(&n, Some(0.25)), "24.0 MB / 96.0 MB \u{00B7} 4.0 MB/s \u{00B7} 0:18");
        assert_eq!(line(&n, None), "24.0 MB \u{00B7} 4.0 MB/s");
        n.speed = 0.0;
        n.count = 2;
        assert_eq!(line(&n, Some(0.25)), "24.0 MB");
        assert_eq!(amount(1023.0 * 1024.0), "1.0 MB");
    }
}
