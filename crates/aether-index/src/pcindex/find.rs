//! Finds names in the index: collect candidates folder by folder, check them, score them, keep the best.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::cmp::Ordering;
use std::ops::Range;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Instant;

use super::read::{spread, threads};
use super::trail::Folders;
use super::{Ask, BULK, Hits, How, Index, Item, NONE, Sort, minutes};
use crate::fold::natural_cmp;
use crate::search::{About, Close, Passed, behind, good, rank};

/// So many folders are looked at in one go. A multiple of 64.
const PART: usize = 512;
/// With fewer good names than this, those that come close are added.
const FEW: usize = 5;
/// In `known`: how deep the folder is, from here on.
const DEEP: u32 = 40;

/// A name that fits, with what its place in the list depends on.
struct Hit {
    rank: u32,
    len: u32,
    item: Item,
}

struct Search<'a> {
    index: &'a Index,
    ask: &'a Ask<'a>,
    /// Look for names that only come close.
    close: Option<Close<'a>>,
    /// For each folder, which words its path already has (one bit per word), and how deep it is. Only for `ranges` and what is above.
    known: Vec<u64>,
    /// Where to look.
    ranges: &'a [Range<u32>],
    /// For each folder, its place in a list ordered by path. Only for `Sort::Path`.
    places: Vec<u32>,
    /// Folders in which the list doesn't know when a file changed.
    undated: &'a [Range<u32>],
    late: AtomicBool,
    /// The folders with a name that has the words, or that were not looked at.
    open: Folders,
}

impl Index {
    pub fn find(&self, ask: &Ask) -> Hits {
        let places = if matches!(ask.sort, Sort::Path(_)) { self.folder_order() } else { Vec::new() };
        let ranges = self.ranges(ask.under);
        let undated = self.undated();
        let new = |close, known, places| Search { index: self, ask, close, ranges: &ranges, known, places, undated: &undated, late: AtomicBool::new(false), open: Folders::none(self.dirs.len()) };
        let words = ask.query.words();
        let before = self.trail.open(words);
        let s = new(None, self.known(ask, &ranges), places);
        let (mut v, mut total, mut whole) = s.gather(|i| before.as_ref().is_none_or(|b| b.has(i)));
        let mut late = s.late.into_inner();
        if whole && !words.is_empty() {
            // Nobody has looked at the folders between the ranges.
            let mut from = 0;
            for r in ranges.iter().chain([&(self.dirs.len() as u32..0)]) {
                (from..r.start).for_each(|i| s.open.add(i as usize));
                from = r.end;
            }
            self.trail.keep(words, s.open);
        }
        let exact = total;
        // In another order than the best first, names that only come close would stand between the others.
        let enough = if ask.sort == Sort::Best { v.iter().filter(|h| good(h.rank, words)).count() >= FEW } else { total > 0 };
        if ask.close && whole && exact == 0 {
            for (text, query) in ask.query.in_other_layouts() {
                let hits = self.find(&Ask { query: &query, close: false, ..*ask });
                if hits.total > 0 {
                    return Hits { how: How::OtherKeys(text), ..hits };
                }
            }
        }
        if ask.close && whole && !enough {
            if let Some(close) = Close::new(ask.query) {
                let s = new(Some(close), s.known, s.places);
                let (more, n, all) = s.gather(|_| true);
                v.extend(more);
                (total, whole, late) = (total + n, all, late | s.late.load(Relaxed));
                s.finish(&mut v);
                return Hits { items: items(v), total, how: if exact == 0 && total > 0 { How::Close } else { How::Exact }, complete: whole && !late };
            }
        }
        Hits { items: items(v), total, how: How::Exact, complete: whole && !late }
    }

    fn known(&self, ask: &Ask, ranges: &[Range<u32>]) -> Vec<u64> {
        let mut known = vec![0u64; self.dirs.len()];
        for r in ranges {
            let mut above = Vec::new();
            let mut at = self.dirs.get(r.start as usize).map_or(NONE, |d| d.parent);
            while at != NONE {
                above.push(at);
                at = self.dirs[at as usize].parent;
            }
            // Every folder comes after the one it is in.
            for i in above.into_iter().rev().chain(r.clone()) {
                let d = &self.dirs[i as usize];
                let has = if d.parent == NONE {
                    0
                } else {
                    let above = known[d.parent as usize];
                    above + if deep(above) < 255 { 1 << DEEP } else { 0 }
                };
                known[i as usize] = has | ask.query.words_in(self.dir_name(d), has);
            }
        }
        known
    }

    /// The place of every folder in a list ordered by path, each followed by what is in it.
    fn folder_order(&self) -> Vec<u32> {
        let mut by_parent: Vec<u32> = (0..self.dirs.len() as u32).collect();
        let dir = |i: u32| &self.dirs[i as usize];
        by_parent.sort_unstable_by(|&a, &b| {
            dir(a).parent.cmp(&dir(b).parent).then_with(|| natural_cmp(self.dir_name(dir(a)), self.dir_name(dir(b)))).then(a.cmp(&b))
        });
        // Where the subfolders of each folder are in `by_parent`.
        let below = |p: u32| {
            let from = by_parent.partition_point(|&i| dir(i).parent < p);
            from..from + by_parent[from..].partition_point(|&i| dir(i).parent == p)
        };
        let mut out = vec![0; self.dirs.len()];
        let mut todo: Vec<u32> = by_parent[below(NONE)].iter().rev().copied().collect();
        let mut n = 0;
        while let Some(i) = todo.pop() {
            n += 1;
            out[i as usize] = n;
            todo.extend(by_parent[below(i)].iter().rev());
        }
        out
    }
}

/// Of two names that fit equally well the shorter one comes first, and one that is not hidden deep in folders.
fn hit(item: Item, name: &str, rank: u32, above: u64) -> Hit {
    Hit { rank, len: name.chars().count() as u32 + 2 * deep(above), item }
}

fn deep(known: u64) -> u32 {
    (known >> DEEP) as u32 & 255
}

fn items(v: Vec<Hit>) -> Vec<Item> {
    v.into_iter().map(|h| h.item).collect()
}

impl Search<'_> {
    /// Looks through the folders that `may` have something. Gives the best names in order, the number of all, and whether it was not
    /// stopped.
    fn gather(&self, may: impl Fn(usize) -> bool + Sync) -> (Vec<Hit>, usize, bool) {
        let part = |i: u32| i / PART as u32;
        let parts: Vec<Range<u32>> = self.ranges.iter().filter(|r| !r.is_empty()).flat_map(|r| {
            (part(r.start)..=part(r.end - 1)).map(|p| r.start.max(p * PART as u32)..r.end.min((p + 1) * PART as u32))
        }).collect();
        let cut = AtomicBool::new(false);
        let best = Mutex::new((Vec::<Hit>::new(), 0usize));
        spread(parts.len(), threads(false), |p| {
            if (self.ask.stopped)() {
                return cut.store(true, Relaxed);
            }
            let mut mine = Vec::new();
            let total: usize = parts[p].clone().filter(|&i| may(i as usize)).map(|i| self.folder(i, &mut mine)).sum();
            if total > 0 {
                self.keep_first(&mut mine);
                let mut g = best.lock().unwrap_or_else(|e| e.into_inner());
                g.1 += total;
                g.0.append(&mut mine);
                // Only what can still be among the first is kept, however many there are.
                if g.0.len() >= self.ask.limit.max(1024) * 4 {
                    self.keep_first(&mut g.0);
                }
            }
        });
        let (mut v, total) = best.into_inner().unwrap_or_else(|e| e.into_inner());
        self.finish(&mut v);
        (v, total, !cut.into_inner())
    }

    fn finish(&self, v: &mut Vec<Hit>) {
        self.keep_first(v);
        v.sort_unstable_by(|a, b| self.order(a, b));
        v.truncate(self.ask.limit);
    }

    /// Can a name in this folder fit? One look at all of them together.
    fn may_have(&self, dir: u32, known: u64) -> bool {
        let names = self.index.names_of(dir);
        match &self.close {
            None => self.ask.query.has_words_folded(names, known),
            Some(close) => close.maybe(names, known),
        }
    }

    /// The rank of a name whose folder is `above` and has the `flags`. None: it doesn't have the words, or for names that come
    /// close: it has them, and was found before.
    fn rank(&self, name: &str, flags: u32, above: u64) -> Option<u32> {
        let (query, bulk) = (self.ask.query, flags & BULK != 0);
        let has = query.has_words(name, above);
        match &self.close {
            None => has.then(|| if self.ask.sort == Sort::Best { rank(name, query.words(), bulk) } else { 0 }),
            Some(_) if has => None,
            Some(close) => close.rank(name, above).map(|r| r + if bulk { behind(query.words()) } else { 0 }),
        }
    }

    /// Add what fits in one folder, and give the number of it. The folder itself counts as one of the names.
    fn folder(&self, i: u32, out: &mut Vec<Hit>) -> usize {
        let index = self.index;
        let known = self.known[i as usize];
        let d = &index.dirs[i as usize];
        if self.ask.skip_bulk && d.flags & BULK != 0 {
            self.open.add(i as usize);
            return 0;
        }
        // Most folders have none of the words anywhere: one look at all their names together settles that.
        if !self.may_have(i, known) {
            return 0;
        }
        let before = out.len();
        let mut open = false;
        // The folder itself is found by its own name and by what the path above it has.
        if d.parent != NONE {
            let it = Item { dir: i, file: NONE };
            let above = || Cow::Owned(index.folder(it));
            let known = self.known[d.parent as usize];
            if let Some(rank) = self.rank(index.dir_name(d), d.flags, known) {
                open = true;
                if self.fits(it, index.dir_name(d), 0, above) {
                    out.push(hit(it, index.dir_name(d), rank, known));
                }
            }
        }
        let path = OnceCell::new();
        for file in d.first..d.first + d.count {
            let it = Item { dir: i, file };
            let name = index.file_name(d, file);
            let Some(rank) = self.rank(name, d.flags, known) else { continue };
            open = true;
            let here = || Cow::Borrowed(path.get_or_init(|| index.dir_path(i)).as_str());
            if self.fits(it, name, index.size(it), here) {
                out.push(hit(it, name, rank, known));
            }
        }
        if open {
            self.open.add(i as usize);
        }
        out.len() - before
    }

    /// Does the file fit the filters? That it has the words is known already.
    fn fits<'p>(&self, it: Item, name: &str, size: u64, dir: impl FnOnce() -> Cow<'p, str>) -> bool {
        let (ask, is_dir) = (self.ask, it.file == NONE);
        if !(ask.keep)(name, is_dir) {
            return false;
        }
        let about = About { is_dir, size, changed: self.changed(it) };
        match ask.query.passes(name, about, dir, || Instant::now() > ask.until || (ask.stopped)()) {
            Passed::Yes => true,
            Passed::No => false,
            Passed::Late => {
                self.late.store(true, Relaxed);
                false
            }
        }
    }

    /// When the item changed. None: only the disk knows.
    fn changed(&self, it: Item) -> Option<u32> {
        if self.undated.iter().any(|r| r.contains(&it.dir)) {
            return None;
        }
        let changed = if it.file == NONE { minutes(self.index.dirs[it.dir as usize].date) } else { self.index.file(it.file).changed };
        (changed != 0).then_some(changed)
    }

    /// The order of the list. Two different items are never equal, so the list stays the same from search to search.
    fn order(&self, a: &Hit, b: &Hit) -> Ordering {
        let (index, x, y) = (self.index, a.item, b.item);
        let names = || natural_cmp(index.name(x), index.name(y));
        let up = match self.ask.sort {
            Sort::Best => (a.rank, a.len).cmp(&(b.rank, b.len)),
            Sort::Name(_) => names(),
            Sort::Path(_) => self.place(x).cmp(&self.place(y)).then_with(names),
            Sort::Modified(_) => index.modified_minutes(x).cmp(&index.modified_minutes(y)).then_with(names),
            Sort::Size(_) => index.size(x).cmp(&index.size(y)).then_with(names),
        };
        let up = up.then_with(|| (x.dir, x.file).cmp(&(y.dir, y.file)));
        if matches!(self.ask.sort, Sort::Name(false) | Sort::Path(false) | Sort::Modified(false) | Sort::Size(false)) { up.reverse() } else { up }
    }

    fn place(&self, it: Item) -> u32 {
        let d = if it.file == NONE { self.index.dirs[it.dir as usize].parent } else { it.dir };
        if d == NONE { 0 } else { self.places[d as usize] }
    }

    /// Drop everything that can't be shown, in no order.
    fn keep_first(&self, v: &mut Vec<Hit>) {
        let most = self.ask.limit.max(1);
        if v.len() > most {
            v.select_nth_unstable_by(most - 1, |a, b| self.order(a, b));
            v.truncate(most);
        }
    }
}
