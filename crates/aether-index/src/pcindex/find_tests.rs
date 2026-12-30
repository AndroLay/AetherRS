//! The quick search against a slow one that is too simple to be wrong: random names in many scripts, random questions, and both
//! have to give the same list.

use std::time::{Duration, Instant};

use super::read::Listing;
use super::*;
use crate::fold::fold;
use crate::search::{Word, rank};

/// Random numbers that are the same in every run.
struct Dice(u64);
impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }

    fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.roll(from.len())]
    }
}

const PARTS: [&str; 34] = [
    "report", "Report", "REPORT", "lap", "Laporan", "data", "2025", "2", "10", "007", "a", "B", "Café", "cafe\u{301}", "Résumé", "Straße", "łódź",
    "Şehir", "naïve", "ПРИВЕТ", "привет", "Ёлка", "Йод", "и\u{306}од", "日本語", "写真", "カメラ", "한글", "🎉", "👩‍👩‍👧", "ΆΛΦΑ", "İstanbul", "x", "backup",
];
const GAPS: [&str; 6] = [" ", "-", "_", ".", "", " (1) "];
const ENDS: [&str; 7] = [".txt", ".JPG", ".pdf", ".rs", ".tar.gz", "", ".Docx"];

fn name(d: &mut Dice) -> String {
    // Now and then one that is far too long.
    let parts = if d.roll(40) == 0 { 60 } else { 1 + d.roll(4) };
    let mut out = String::new();
    for i in 0..parts {
        if i > 0 {
            out.push_str(d.pick(&GAPS));
        }
        out.push_str(d.pick(&PARTS));
    }
    out
}

fn index(d: &mut Dice, folders: usize) -> Index {
    let mut out = Index::default();
    for i in 0..folders {
        let parent = if i < 2 { NONE } else { d.roll(i) as u32 };
        let own = if i < 2 { ["C:", "D:"][i].to_string() } else { name(d) };
        let mut l = Listing { frn: i as u64 + 1, ..Default::default() };
        // Folders with more names than one part of the search has folders, and empty ones.
        for _ in 0..[0, 1, 3, 30][d.roll(4)] {
            l.names.push_str(&name(d));
            l.names.push_str(d.pick(&ENDS));
            l.files.push(File { end: l.names.len() as u32, size: pack_size(d.roll(5000) as u64) });
        }
        let flags = if d.roll(5) == 0 { BULK } else { 0 };
        out.push(parent, &own, flags, &l);
    }
    assert!(out.sound());
    out.in_order()
}

/// What somebody may type: a piece of a name that exists, in any case, or a word that may not.
fn word(d: &mut Dice, index: &Index) -> String {
    let from = if d.roll(8) == 0 {
        name(d)
    } else {
        let dir = d.roll(index.dirs.len());
        let f = &index.dirs[dir];
        if f.count > 0 { index.file_name(f, f.first + d.roll(f.count as usize) as u32).to_string() } else { index.dir_name(f).to_string() }
    };
    let letters: Vec<char> = from.chars().collect();
    let at = d.roll(letters.len());
    let piece: String = letters[at..].iter().take(1 + d.roll(6)).collect();
    let piece = piece.replace([' ', ':', '-'], "");
    match d.roll(3) {
        0 => piece.to_uppercase(),
        1 => piece.to_lowercase(),
        _ => piece,
    }
}

/// The rules, written down as plainly as possible.
struct Rules {
    words: Vec<String>,
    not: Option<String>,
    ends: Option<&'static str>,
    folders: Option<bool>,
    more_than: Option<u64>,
}

impl Rules {
    fn text(&self) -> String {
        let mut out = self.words.join(" ");
        if let Some(n) = &self.not {
            out += &format!(" -{n}");
        }
        if let Some(e) = self.ends {
            out += &format!(" ext:{e}");
        }
        if let Some(f) = self.folders {
            out += if f { " type:folder" } else { " type:file" };
        }
        if let Some(n) = self.more_than {
            out += &format!(" size:>{n}");
        }
        out
    }

    fn fits(&self, path: &str, name: &str, is_dir: bool, size: u64) -> bool {
        let has = |w: &String| fold(path).contains(&*fold(w));
        self.words.iter().all(has)
            && !self.not.as_ref().is_some_and(has)
            && self.ends.is_none_or(|e| name.to_ascii_lowercase().ends_with(&format!(".{e}")))
            && self.folders.is_none_or(|f| f == is_dir)
            && self.more_than.is_none_or(|n| !is_dir && size > n)
    }
}

/// Every item of the index in the order of the numbers.
fn items(i: &Index) -> Vec<Item> {
    let mut out = Vec::new();
    for (dir, d) in i.dirs.iter().enumerate() {
        let dir = dir as u32;
        if d.parent != NONE {
            out.push(Item { dir, file: NONE });
        }
        out.extend((d.first..d.first + d.count).map(|file| Item { dir, file }));
    }
    out
}

fn slow(i: &Index, r: &Rules, under: Option<u32>, limit: usize) -> (Vec<Item>, usize) {
    let inside = |it: Item| {
        let mut at = it.dir;
        loop {
            if Some(at) == under {
                return true;
            }
            at = i.dirs[at as usize].parent;
            if at == NONE {
                return under.is_none();
            }
        }
    };
    let mut all: Vec<Item> = items(i)
        .into_iter()
        .filter(|&it| inside(it) && r.fits(&i.path(it).to_string_lossy(), i.name(it), it.file == NONE, i.size(it)))
        .collect();
    let total = all.len();
    let words: Vec<Word> = r.words.iter().map(|w| Word::new(w)).collect();
    // How many folders are above the one the item is in.
    let deep = |it: Item| {
        let mut at = if it.file == NONE { i.dirs[it.dir as usize].parent } else { it.dir };
        let mut n = 0;
        while i.dirs[at as usize].parent != NONE {
            at = i.dirs[at as usize].parent;
            n += 1;
        }
        n
    };
    all.sort_by_key(|&it| {
        let bulk = i.dirs[it.dir as usize].flags & BULK != 0;
        (rank(i.name(it), &words, bulk), i.name(it).chars().count() + 2 * deep(it), it.dir, it.file)
    });
    all.truncate(limit);
    (all, total)
}

#[test]
fn the_quick_search_finds_what_the_slow_one_finds() {
    let mut d = Dice(0x5EED_2026_1230);
    for round in 0..12 {
        let i = index(&mut d, [3, 40, 700][round % 3]);
        for _ in 0..60 {
            let mut words: Vec<String> = (0..d.roll(4)).map(|_| word(&mut d, &i)).collect();
            words.retain(|w| !w.is_empty() && !w.starts_with('!') && !fold(w).is_empty());
            let r = Rules {
                words,
                not: (d.roll(5) == 0).then(|| word(&mut d, &i)).filter(|w| !w.is_empty() && !fold(w).is_empty()),
                ends: (d.roll(5) == 0).then(|| *d.pick(&["jpg", "pdf", "gz", "docx"])),
                folders: (d.roll(5) == 0).then(|| d.roll(2) == 0),
                more_than: (d.roll(5) == 0).then(|| d.roll(5000) as u64),
            };
            let under = (d.roll(3) == 0).then(|| d.roll(i.dirs.len()) as u32);
            let limit = *d.pick(&[1, 7, 100_000]);
            let text = r.text();
            let query = Query::parse(&text);
            let list: Vec<u32> = under.into_iter().collect();
            let h = i.find(&Ask { under: &list, ..Ask::new(&query, limit, Instant::now() + Duration::from_secs(60)) });
            assert_eq!((h.items, h.total), slow(&i, &r, under, limit), "{text:?} under {under:?}, first {limit}");
            assert!(h.complete);
        }
    }
}

/// Searches in the same list build on each other. Every letter that is added or taken away, and every change of place in between, has
/// to give what a search that knows nothing gives.
#[test]
fn typing_and_taking_back_find_the_same() {
    let mut d = Dice(20_261_231);
    for _ in 0..4 {
        let i = index(&mut d, 300);
        for _ in 0..12 {
            let words: Vec<String> = (0..2).map(|_| word(&mut d, &i)).filter(|w| !w.is_empty() && !w.starts_with('!')).collect();
            let typed: Vec<char> = words.join(" ").chars().collect();
            let there_and_back = (1..=typed.len()).chain((1..typed.len()).rev());
            for n in there_and_back {
                let text: String = typed[..n].iter().collect();
                let words: Vec<String> = text.split(' ').filter(|w| !w.is_empty()).map(Into::into).collect();
                if words.iter().any(|w| fold(w).is_empty()) {
                    continue;
                }
                let r = Rules { words, not: None, ends: None, folders: None, more_than: None };
                let under = (d.roll(3) == 0).then(|| d.roll(i.dirs.len()) as u32);
                let list: Vec<u32> = under.into_iter().collect();
                let (query, until) = (Query::parse(&text), Instant::now() + Duration::from_secs(60));
                if d.roll(4) == 0 {
                    // One that nobody waited for must leave nothing behind.
                    i.find(&Ask { stopped: &|| true, ..Ask::new(&query, 7, until) });
                }
                let h = i.find(&Ask { under: &list, ..Ask::new(&query, 7, until) });
                assert_eq!((h.items, h.total), slow(&i, &r, under, 7), "{text:?} under {under:?}");
            }
        }
    }
}

/// However it is sorted, a short list is the beginning of the long one.
#[test]
fn a_short_list_is_the_start_of_the_long_one() {
    let mut d = Dice(77);
    let i = index(&mut d, 700);
    let q = Query::parse("a");
    for sort in [Sort::Best, Sort::Name(true), Sort::Name(false), Sort::Path(true), Sort::Path(false), Sort::Size(true), Sort::Size(false)] {
        let get = |limit| i.find(&Ask { sort, ..Ask::new(&q, limit, Instant::now()) }).items;
        let all = get(usize::MAX / 8);
        assert!(all.len() > 100);
        for n in [1, 10, 99] {
            assert_eq!(get(n), all[..n]);
        }
    }
}

/// How long one letter takes, with names made up on the spot, so that numbers from different PCs can be compared:
/// `cargo test -p aether-index --release -- --ignored typing_times --nocapture`.
#[test]
#[ignore = "takes minutes and needs a quiet PC"]
fn typing_times() {
    const TYPED: [&str; 8] = ["laporan 2025", "report ext:pdf", "привет", "日本", "zzqqxx", "x", "data lap 10", "backup size:>4kb"];
    let mb = |bytes: usize| bytes as f64 / (1 << 20) as f64;
    for files in [100_000, 1_000_000, 4_000_000] {
        let mut d = Dice(files as u64);
        // `index` gives 8.5 files per folder on average.
        let mut i = index(&mut d, files * 2 / 17);
        i.shrink();
        let ram = i.dirs.len() * size_of::<Dir>() + i.files.len() * size_of::<File>() + i.pool.len();
        let file = std::env::temp_dir().join(format!("aether-typing-{}.idx", std::process::id()));
        let t = Instant::now();
        i.save(&file).unwrap();
        let (saved, size) = (t.elapsed(), std::fs::metadata(&file).unwrap().len() as usize);
        let t = Instant::now();
        let i = Index::load(&file).unwrap();
        println!("\n{} files, {} folders: {:.0} MB in memory, {:.0} MB on disk, save {saved:?}, load {:?}", i.files.len(), i.dirs.len(), mb(ram), mb(size), t.elapsed());
        let _ = std::fs::remove_file(&file);
        let t = Instant::now();
        i.names_of(0);
        println!("copies of names outside plain Latin: {:?}", t.elapsed());
        let mut all = Vec::new();
        for text in TYPED {
            let mut mine = Vec::new();
            for end in text.char_indices().map(|(at, c)| at + c.len_utf8()) {
                for _ in 0..5 {
                    let t = Instant::now();
                    let h = i.find(&Ask::new(&Query::parse(&text[..end]), 600, Instant::now() + Duration::from_secs(60)));
                    mine.push((t.elapsed(), h.total));
                }
            }
            let slowest = mine.iter().max().unwrap();
            println!("  {text:<18} slowest letter {:>9.2?} ({} found)", slowest.0, slowest.1);
            all.extend(mine.into_iter().map(|m| m.0));
        }
        all.sort();
        println!("  p50 {:.2?}, p95 {:.2?} (goal at 1 million: p95 16 ms)", all[all.len() / 2], all[all.len() * 95 / 100]);
    }
}
