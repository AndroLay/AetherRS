//! Finds names in the index: collect candidates folder by folder, check them, score them, keep the best.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::cmp::Ordering;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Instant;

use super::read::{spread, threads};
use super::trail::Folders;
use super::{Ask, BULK, Hits, Index, Item, NONE, Sort, unpack_size};
use crate::fold::natural_cmp;
use crate::search::{Passed, rank};

/// So many folders are looked at in one go. A multiple of 64.
const PART: usize = 512;
/// In `known`: the folder is one of those to look in, or inside one.
const IN: u64 = 1 << 63;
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
    /// For each folder, which words its path already has (one bit per word), and `IN`.
    known: Vec<u64>,
    /// For each folder, its place in a list ordered by path. Only for `Sort::Path`.
    places: Vec<u32>,
    late: AtomicBool,
    /// The folders with a name that has the words, or that were not looked at.
    open: Folders,
}

impl Index {
    pub fn find(&self, ask: &Ask) -> Hits {
        let places = if matches!(ask.sort, Sort::Path(_)) { self.folder_order() } else { Vec::new() };
        let s = Search { index: self, ask, known: self.known(ask), places, late: AtomicBool::new(false), open: Folders::none(self.dirs.len()) };
        let words = ask.query.words();
        let before = self.trail.open(words);
        let cut = AtomicBool::new(false);
        let best = Mutex::new((Vec::<Hit>::new(), 0usize));
        spread(self.dirs.len().div_ceil(PART), threads(false), |p| {
            if (ask.stopped)() {
                return cut.store(true, Relaxed);
            }
            let mut mine = Vec::new();
            let part = (p * PART..((p + 1) * PART).min(self.dirs.len())).filter(|&i| before.as_ref().is_none_or(|b| b.has(i)));
            let total: usize = part.map(|i| s.folder(i as u32, &mut mine)).sum();
            if total > 0 {
                s.keep_first(&mut mine);
                let mut g = best.lock().unwrap_or_else(|e| e.into_inner());
                g.1 += total;
                g.0.append(&mut mine);
                // Only what can still be among the first is kept, however many there are.
                if g.0.len() >= ask.limit.max(1024) * 4 {
                    s.keep_first(&mut g.0);
                }
            }
        });
        let (mut v, total) = best.into_inner().unwrap_or_else(|e| e.into_inner());
        s.keep_first(&mut v);
        v.sort_unstable_by(|a, b| s.order(a, b));
        v.truncate(ask.limit);
        let whole = !cut.into_inner();
        if whole && !words.is_empty() {
            self.trail.keep(words, s.open);
        }
        Hits { items: v.into_iter().map(|h| h.item).collect(), total, complete: whole && !s.late.into_inner() }
    }

    fn known(&self, ask: &Ask) -> Vec<u64> {
        let mut known = vec![0u64; self.dirs.len()];
        for (i, d) in self.dirs.iter().enumerate() {
            // Children always come after their parent.
            let mut has = if d.parent != NONE {
                let above = known[d.parent as usize];
                above + if deep(above) < 255 { 1 << DEEP } else { 0 }
            } else if ask.under.is_empty() {
                IN
            } else {
                0
            };
            if ask.under.contains(&(i as u32)) {
                has |= IN;
            }
            known[i] = has | ask.query.words_in(self.dir_name(d), has);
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

fn deep(known: u64) -> u32 {
    (known >> DEEP) as u32 & 255
}

impl Search<'_> {
    /// Add what fits in one folder, and give the number of it. The folder itself counts as one of the names.
    fn folder(&self, i: u32, out: &mut Vec<Hit>) -> usize {
        let index = self.index;
        let known = self.known[i as usize];
        let d = &index.dirs[i as usize];
        if known & IN == 0 || (self.ask.skip_bulk && d.flags & BULK != 0) {
            self.open.add(i as usize);
            return 0;
        }
        // Most folders have none of the words anywhere: one look at all their names together settles that.
        if !self.ask.query.has_words_folded(index.names_of(i), known) {
            return 0;
        }
        let before = out.len();
        let mut open = false;
        // The folder itself is found by its own name and by what the path above it has.
        if d.parent != NONE {
            let it = Item { dir: i, file: NONE };
            let above = || Cow::Owned(index.folder(it));
            let known = self.known[d.parent as usize];
            if self.ask.query.has_words(index.dir_name(d), known) {
                open = true;
                if self.fits(it, index.dir_name(d), 0, above) {
                    out.push(self.score(it, index.dir_name(d), d.flags, known));
                }
            }
        }
        let path = OnceCell::new();
        for file in d.first..d.first + d.count {
            let it = Item { dir: i, file };
            let name = index.file_name(d, file);
            if !self.ask.query.has_words(name, known) {
                continue;
            }
            open = true;
            let here = || Cow::Borrowed(path.get_or_init(|| index.dir_path(i)).as_str());
            if self.fits(it, name, unpack_size(index.files[file as usize].size), here) {
                out.push(self.score(it, name, d.flags, known));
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
        match ask.query.passes(name, is_dir, size, dir, || Instant::now() > ask.until || (ask.stopped)()) {
            Passed::Yes => true,
            Passed::No => false,
            Passed::Late => {
                self.late.store(true, Relaxed);
                false
            }
        }
    }

    /// Of two names that fit equally well the shorter one comes first, and one that is not hidden deep in folders.
    fn score(&self, item: Item, name: &str, flags: u32, above: u64) -> Hit {
        let rank = if self.ask.sort == Sort::Best { rank(name, self.ask.query.words(), flags & BULK != 0) } else { 0 };
        Hit { rank, len: name.chars().count() as u32 + 2 * deep(above), item }
    }

    /// The order of the list. Two different items are never equal, so the list stays the same from search to search.
    fn order(&self, a: &Hit, b: &Hit) -> Ordering {
        let (index, x, y) = (self.index, a.item, b.item);
        let names = || natural_cmp(index.name(x), index.name(y));
        let up = match self.ask.sort {
            Sort::Best => (a.rank, a.len).cmp(&(b.rank, b.len)),
            Sort::Name(_) => names(),
            Sort::Path(_) => self.place(x).cmp(&self.place(y)).then_with(names),
            Sort::Size(_) => index.size(x).cmp(&index.size(y)).then_with(names),
        };
        let up = up.then_with(|| (x.dir, x.file).cmp(&(y.dir, y.file)));
        if matches!(self.ask.sort, Sort::Name(false) | Sort::Path(false) | Sort::Size(false)) { up.reverse() } else { up }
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
