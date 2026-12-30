//! What is in the files of the folders somebody chose, so that `content:` doesn't have to open those without the words.
//!
//! Of each file only a filter is kept: which three bytes in a row its text has. It can say "perhaps" when a word isn't there, and then
//! the file is read as always, but never "no" when it is. Nothing is kept unless a folder was chosen in Settings. `aether index` makes
//! it with the least priority, not on battery, and it goes when the last folder is taken out.

use std::io::{BufWriter, Write};
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};

use super::map::{Column, Map, Plain, raw};
use super::store::{alone, lists, newest, next, place};
use super::{Index, Item, minutes};
use crate::content;
use crate::search::Word;

const MAGIC: &[u8; 8] = b"AETXMK01";
pub(super) const NAME: &str = "text-marks";
/// Larger files have nearly everything in them: a filter would say "perhaps" to every word.
const MAX_FILE: u64 = 64 << 20;
/// Of one filter, and of all together, in bytes.
const MAX_MARKS: usize = 64 << 10;
const MAX_ALL: usize = 256 << 20;

/// The filter of one file. Its path is only here as a number.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
#[repr(C)]
struct Entry {
    path: u64,
    size: u64,
    /// Minutes since 1601.
    changed: u32,
    /// The filter: from this one on, so many of `bits`.
    from: u32,
    count: u32,
    unused: u32,
}

// SAFETY: numbers in C order, which fill it completely.
unsafe impl Plain for Entry {}

/// The filters of all files, ordered by `path`.
#[derive(Default, Debug)]
struct Marks {
    entries: Column<Entry>,
    bits: Column<u64>,
}

impl Marks {
    fn load(path: &Path) -> Option<Marks> {
        let map = Map::open(path)?;
        let head = map.get(..16).filter(|h| h.starts_with(MAGIC))?;
        let count = usize::try_from(u64::from_le_bytes(head[8..].try_into().ok()?)).ok()?;
        let bits_at = 16 + count.checked_mul(size_of::<Entry>())?;
        let bits = map.len().checked_sub(bits_at)?;
        let out = Marks { entries: Column::mapped(&map, 16, count)?, bits: Column::mapped(&map, bits_at, bits / 8)? };
        let sound = bits % 8 == 0 && out.entries.is_sorted_by_key(|e| e.path) && out.entries.iter().all(|e| e.count.is_power_of_two() && out.of(e).len() == e.count as usize);
        sound.then_some(out)
    }

    fn save(&self, path: &Path) -> std::io::Result<()> {
        let tmp = path.with_extension(format!("tmp{}", std::process::id()));
        let write = || {
            let mut f = BufWriter::with_capacity(1 << 20, std::fs::File::create(&tmp)?);
            f.write_all(MAGIC)?;
            f.write_all(&(self.entries.len() as u64).to_le_bytes())?;
            f.write_all(raw(&self.entries))?;
            f.write_all(raw(&self.bits))?;
            f.flush()
        };
        let moved = write().and_then(|()| std::fs::rename(&tmp, path));
        if moved.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        moved
    }

    fn of(&self, e: &Entry) -> &[u64] {
        self.bits.get(e.from as usize..e.from as usize + e.count as usize).unwrap_or_default()
    }

    fn entry(&self, path: u64) -> Option<&Entry> {
        self.entries.binary_search_by_key(&path, |e| e.path).ok().map(|i| &self.entries[i])
    }

    fn add(&mut self, path: u64, size: u64, changed: u32, bits: &[u64]) {
        let from = self.bits.len() as u32;
        self.bits.own().extend_from_slice(bits);
        self.entries.own().push(Entry { path, size, changed, from, count: bits.len() as u32, unused: 0 });
    }
}

/// The place of three bytes in a filter with `len` numbers of 64 bits, which is a power of two. Two places for each.
fn places(three: [u8; 3], len: usize) -> [(usize, u64); 2] {
    let hash = u64::from(u32::from_le_bytes([three[0], three[1], three[2], 0])).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    [hash >> 40, (hash >> 16) & 0xFF_FFFF].map(|h| ((h as usize / 64) & (len - 1), 1 << (h % 64)))
}

fn threes(text: &str) -> impl Iterator<Item = [u8; 3]> + '_ {
    text.as_bytes().windows(3).map(|w| [w[0], w[1], w[2]])
}

/// Which three bytes were seen, one bit each, and a list of them.
struct Seen {
    all: Vec<u64>,
    list: Vec<[u8; 3]>,
}

impl Default for Seen {
    fn default() -> Self {
        Seen { all: vec![0; 1 << 18], list: Vec::new() }
    }
}

impl Seen {
    fn add(&mut self, text: &str) {
        for three in threes(text) {
            let at = u32::from_le_bytes([three[0], three[1], three[2], 0]) as usize;
            let (word, bit) = (&mut self.all[at / 64], 1 << (at % 64));
            if *word & bit == 0 {
                *word |= bit;
                self.list.push(three);
            }
        }
    }

    /// The filter of what was seen, ready for the next file. With too much in it for one that is of any use, it is one that always
    /// says "perhaps".
    fn take(&mut self) -> Vec<u64> {
        // With 6 bits for each, a word of four letters that isn't there gets through about once in 150 files.
        let len = (self.list.len() * 6).div_ceil(64).next_power_of_two();
        let mut bits = (len * 8 <= MAX_MARKS).then(|| vec![0; len]);
        for three in self.list.drain(..) {
            self.all[u32::from_le_bytes([three[0], three[1], three[2], 0]) as usize / 64] = 0;
            for (at, bit) in places(three, len) {
                if let Some(bits) = &mut bits {
                    bits[at] |= bit;
                }
            }
        }
        bits.unwrap_or_else(|| vec![u64::MAX])
    }
}

/// A path as a number, however its letters are written.
fn number(path: &str) -> u64 {
    path.to_lowercase().bytes().fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3))
}

fn may_have(filter: &[u64], words: &[Word]) -> bool {
    let mut all = words.iter().flat_map(|w| threes(w.as_str()));
    all.all(|three| places(three, filter.len()).iter().all(|(at, bit)| filter[*at] & bit != 0))
}

/// The filters while somebody searches. The inner None: there are none.
static KNOWN: Mutex<Option<Option<Arc<Marks>>>> = Mutex::new(None);

fn known() -> MutexGuard<'static, Option<Option<Arc<Marks>>>> {
    KNOWN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Can the file have all these words in its text? False is certain.
pub(crate) fn can_have(path: &Path, words: &[Word]) -> bool {
    let marks = known().get_or_insert_with(|| newest(&place()?, NAME, Marks::load).map(Arc::new)).clone();
    let Some(marks) = marks else { return true };
    let Some(e) = marks.entry(number(&path.to_string_lossy())).filter(|e| !may_have(marks.of(e), words)) else { return true };
    // Written to since: nobody knows what is in it now.
    std::fs::metadata(path).map_or(true, |now| e.size != now.len() || e.changed != minutes(now.last_write_time()))
}

pub(super) fn release() {
    *known() = None;
}

/// The folders chosen in Settings.
fn folders() -> Vec<String> {
    let list = aether_core::ini::IniStore::new().get("search", "inside").unwrap_or_default();
    list.split('|').map(str::trim).filter(|f| !f.is_empty()).map(String::from).collect()
}

/// Read what is new or changed in the chosen folders. For `aether index`, after the list of names is up to date.
pub(super) fn renew(index: &Index) {
    let (Some(dir), Some(_alone)) = (place(), alone("AetherRS-TextMarks")) else { return };
    let under: Vec<u32> = folders().iter().filter_map(|f| index.dir_of(Path::new(f))).collect();
    if under.is_empty() {
        for (_, path) in lists(&dir, NAME) {
            let _ = std::fs::remove_file(path);
        }
        return;
    }
    // The disk serves everybody else first. For the thread only: a whole program in this mode gets too little memory.
    // SAFETY: the thread this runs on; the program ends after this work.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
    let mut old = newest(&dir, NAME, Marks::load).unwrap_or_default();
    loop {
        // Kept every few minutes, so that not all is lost when the PC is switched off.
        let until = Instant::now() + Duration::from_secs(180);
        let (new, done) = old.with_changes(index, &under, &|| Instant::now() > until || on_battery());
        let Some(new) = new else { return };
        let path = next(&dir, NAME);
        if new.save(&path).is_err() || done || on_battery() {
            return;
        }
        old = new;
    }
}

fn on_battery() -> bool {
    let mut now = SYSTEM_POWER_STATUS::default();
    // SAFETY: the structure is written by the call.
    unsafe { GetSystemPowerStatus(&mut now) }.is_ok() && now.ACLineStatus == 0
}

impl Marks {
    /// The filters for the files in these folders, and whether all of them were looked at before `stop`. None: nothing changed.
    fn with_changes(&self, index: &Index, under: &[u32], stop: &dyn Fn() -> bool) -> (Option<Marks>, bool) {
        let mut files: Vec<(u64, Item)> = Vec::new();
        for dir in index.ranges(under).into_iter().flatten() {
            let (d, path) = (&index.dirs[dir as usize], index.dir_path(dir));
            for file in d.first..d.first + d.count {
                let name = index.file_name(d, file);
                if !content::known_binary(Path::new(name)) && (1..=MAX_FILE).contains(&index.size(Item { dir, file })) {
                    files.push((number(&super::join(&path, name)), Item { dir, file }));
                }
            }
        }
        files.sort_unstable_by_key(|f| f.0);
        files.dedup_by_key(|f| f.0);
        let mut out = Marks::default();
        let mut seen = Seen::default();
        let (mut read, mut done) = (0, true);
        for (number, it) in files {
            let path = index.path(it);
            let Ok(about) = std::fs::metadata(&path) else { continue };
            let changed = minutes(about.last_write_time());
            if let Some(e) = self.entry(number).filter(|e| e.size == about.len() && e.changed == changed) {
                out.add(number, e.size, changed, self.of(e));
                continue;
            }
            done = done && !stop() && out.bits.len() * 8 < MAX_ALL;
            // One that was just written to can change again in the same minute, and nobody would notice.
            if !done || super::now().saturating_sub(changed) < 2 {
                continue;
            }
            let whole = content::read_text(&path, 3, &|| false, &mut |text| {
                seen.add(text);
                true
            });
            let filter = seen.take();
            if whole == Some(true) {
                out.add(number, about.len(), changed, &filter);
                read += 1;
            }
        }
        let same = read == 0 && out.entries.len() == self.entries.len();
        ((!same).then_some(out), done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "No" is always right, and is said about nearly every word that isn't there.
    #[test]
    fn a_filter_never_loses_a_word() {
        let mut seen = Seen::default();
        let words: Vec<String> = (0..3000u32).map(|i| format!("w{:x}é", i.wrapping_mul(0x9E37_79B9))).collect();
        seen.add(&crate::fold::fold(&words.join(" ")));
        let filter = seen.take();
        assert!(words.iter().all(|w| may_have(&filter, &[Word::new(w)])));
        let absent = (0..1000u32).map(|i| Word::new(&format!("qz{:x}", i.wrapping_mul(0x85EB_CA6B) | 1 << 31)));
        assert!(absent.filter(|w| may_have(&filter, std::slice::from_ref(w))).count() < 20);
        assert!(may_have(&filter, &[Word::new("ab")]), "too short to say no");
        // The next file starts empty.
        seen.add("xyz");
        let next = seen.take();
        assert!(may_have(&next, &[Word::new("XYZ")]) && !may_have(&next, &[Word::new("xyzz")]));
    }

    #[test]
    fn filters_are_kept_until_a_file_changes() {
        let dir = std::env::temp_dir().join(format!("aether-marks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let old = std::time::SystemTime::now() - Duration::from_secs(3600);
        for (name, text) in [("a.txt", "the zebra crossing"), ("b.md", "nothing here"), ("new.txt", "written just now")] {
            std::fs::write(dir.join(name), text).unwrap();
            if name != "new.txt" {
                std::fs::File::options().write(true).open(dir.join(name)).unwrap().set_modified(old).unwrap();
            }
        }
        let root = dir.to_string_lossy().into_owned();
        let index = Index::build(std::slice::from_ref(&root), false);
        let (marks, done) = Marks::default().with_changes(&index, &[0], &|| false);
        let marks = marks.unwrap();
        assert!(done && marks.entries.len() == 2, "a file that may still change is left for the next time");
        assert!(marks.with_changes(&index, &[0], &|| false).0.is_none(), "nothing to do");
        let file = dir.join("text-marks-1.idx");
        marks.save(&file).unwrap();
        let marks = Marks::load(&file).unwrap();
        let can = |name: &str, word: &str| {
            let e = marks.entry(number(&format!("{root}\\{name}"))).unwrap();
            may_have(marks.of(e), &[Word::new(word)])
        };
        assert!(can("A.TXT", "zebra") && !can("b.md", "zebra") && can("b.md", "nothing"));
        // Damaged files are refused, never followed.
        drop(marks);
        let good = std::fs::read(&file).unwrap();
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 0x5A;
            std::fs::write(&file, &bad).unwrap();
            if let Some(m) = Marks::load(&file) {
                m.entries.iter().for_each(|e| {
                    may_have(m.of(e), &[Word::new("zebra")]);
                });
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
