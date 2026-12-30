//! Finds names in the index.

use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use super::read::{spread, threads};
use super::tags::read_tagged_paths_icase;
use super::{BULK, Hits, Index, Item, NONE, Sort, join, unpack_size};
use crate::fold::natural_cmp;
use crate::live::match_token_core;
use crate::query::{contains_icase, name_relevance, split_query_tokens};

impl Index {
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

    /// Find names. `keep` narrows by name and kind, `under` to some folders (empty = everywhere).
    pub fn find(&self, query: &str, keep: &(dyn Fn(&str, bool) -> bool + Sync), under: &[u32], sort: Sort, limit: usize, until: Instant) -> Hits {
        // Normalize Windows-style multi-word date filters ("date:this week" -> "date:this_week") before splitting.
        let norm_q = query
            .trim()
            .to_lowercase()
            .replace("date:this week", "date:this_week")
            .replace("date:this month", "date:this_month")
            .replace("date:this year", "date:this_year")
            .replace("modified:this week", "modified:this_week")
            .replace("modified:this month", "modified:this_month")
            .replace("modified:this year", "modified:this_year")
            .replace("created:this week", "created:this_week")
            .replace("created:this month", "created:this_month")
            .replace("created:this year", "created:this_year");
        let tokens = split_query_tokens(&norm_q);
        // Extract tag:<name> filters up front into O(1) lowercase path sets.
        let mut tag_sets: Vec<(bool, HashSet<String>)> = Vec::new();
        let mut filtered_tokens = Vec::with_capacity(tokens.len());
        for tok in tokens {
            let (neg, body) = if let Some(b) = tok.strip_prefix('-').or_else(|| tok.strip_prefix('!')) {
                (true, b)
            } else {
                (false, tok.as_str())
            };
            if let Some(tname) = body.strip_prefix("tag:") {
                let want = tname.trim().trim_matches('"');
                if !want.is_empty() {
                    let paths = read_tagged_paths_icase(want);
                    tag_sets.push((neg, paths));
                    continue;
                }
            }
            // Strip scope:pc / scope:folder tokens (handled by caller).
            if body.starts_with("scope:") {
                continue;
            }
            filtered_tokens.push(tok);
        }
        let bare = |t: &String| !t.starts_with(['-', '!']) && !t.contains([':', '*', '\\', '/']);
        let (plain, rest): (Vec<String>, Vec<String>) = filtered_tokens.iter().cloned().partition(bare);
        let plain = &plain[..plain.len().min(32)];
        let needle = plain.first().cloned().unwrap_or_default();
        let asks = |t: &str, p: &[&str]| p.iter().any(|p| t.trim_start_matches(['-', '!']).starts_with(p));
        // These look at the file itself, so they come last.
        let (slow, fast): (Vec<String>, Vec<String>) = rest
            .into_iter()
            .partition(|t| asks(t, &["modified:", "date:", "created:", "hidden:", "content:"]));
        // A kind or a size can be told from the name; the others need the folder's path.
        let paths = !tag_sets.is_empty() || fast.iter().any(|t| !asks(t, &["*.", "ext:", "type:", "kind:", "is:", "size:"]));
        let all = (1u64 << plain.len()) - 1;

        // Which words the path of a folder already has. Bit 63: inside `under`.
        const IN: u64 = 1 << 63;
        let mut has = vec![0u64; self.dirs.len()];
        for (i, d) in self.dirs.iter().enumerate() {
            let mut m = if d.parent == NONE { if under.is_empty() { IN } else { 0 } } else { has[d.parent as usize] };
            if under.contains(&(i as u32)) {
                m |= IN;
            }
            let n = self.dir_name(d);
            for (b, t) in plain.iter().enumerate() {
                if m & (1 << b) == 0 && contains_icase(n, t) {
                    m |= 1 << b;
                }
            }
            has[i] = m;
        }

        // The order of the list. Two different items are never equal, so the list stays the same from search to search.
        let places = if matches!(sort, Sort::Path(_)) { self.folder_order() } else { Vec::new() };
        let place = |it: Item| {
            let d = if it.file == NONE { self.dirs[it.dir as usize].parent } else { it.dir };
            if d == NONE { 0 } else { places[d as usize] }
        };
        let order = |a: &(u32, u32, Item), b: &(u32, u32, Item)| {
            let (x, y) = (a.2, b.2);
            let names = || natural_cmp(self.name(x), self.name(y));
            let up = match sort {
                Sort::Best => (a.0, a.1).cmp(&(b.0, b.1)),
                Sort::Name(_) => names(),
                Sort::Path(_) => place(x).cmp(&place(y)).then_with(names),
                Sort::Size(_) => self.size(x).cmp(&self.size(y)).then_with(names),
            };
            let up = up.then_with(|| (x.dir, x.file).cmp(&(y.dir, y.file)));
            if matches!(sort, Sort::Name(false) | Sort::Path(false) | Sort::Size(false)) { up.reverse() } else { up }
        };
        let first_ones = |v: &mut Vec<(u32, u32, Item)>| {
            let most = limit.max(1);
            if v.len() > most {
                v.select_nth_unstable_by(most - 1, &order);
                v.truncate(most);
            }
        };
        let hits = Mutex::new((Vec::<(u32, u32, Item)>::new(), 0usize));
        let late = AtomicBool::new(false);
        const PART: usize = 512;
        spread(self.dirs.len().div_ceil(PART), threads(false), |p| {
            let mut mine: Vec<(u32, u32, Item)> = Vec::new();
            let mut total = 0;
            for i in p * PART..((p + 1) * PART).min(self.dirs.len()) {
                if has[i] & IN == 0 {
                    continue;
                }
                let d = &self.dirs[i];
                // Most folders have none of the words anywhere: one look at all their names together settles that.
                let text = &self.pool[d.name as usize..if d.count == 0 { d.name + d.len } else { self.files[(d.first + d.count) as usize - 1].end } as usize];
                if !plain.iter().enumerate().all(|(b, t)| has[i] & (1 << b) != 0 || contains_icase(text, t)) {
                    continue;
                }
                let mut own = None::<String>;
                let mut test = |it: Item, name: &str, known: u64, size: u64| {
                    let is_dir = it.file == NONE;
                    if !plain.iter().enumerate().all(|(b, t)| known & (1 << b) != 0 || contains_icase(name, t)) || !keep(name, is_dir) {
                        return;
                    }
                    if !fast.is_empty() || !slow.is_empty() || !tag_sets.is_empty() {
                        let folder;
                        let dir: &str = if !paths && slow.is_empty() {
                            ""
                        } else if is_dir {
                            folder = self.folder(it);
                            &folder
                        } else {
                            own.get_or_insert_with(|| self.dir_path(i as u32))
                        };
                        if !tag_sets.is_empty() {
                            let full_low = join(dir, name).to_ascii_lowercase();
                            if !tag_sets.iter().all(|(neg, set)| if *neg { !set.contains(&full_low) } else { set.contains(&full_low) }) {
                                return;
                            }
                        }
                        if !fast.iter().all(|t| match_token_core(name, dir, is_dir, size, t, false)) {
                            return;
                        }
                        if !slow.is_empty() {
                            if Instant::now() > until {
                                late.store(true, Ordering::Relaxed);
                                return;
                            }
                            if !slow.iter().all(|t| match_token_core(name, dir, is_dir, size, t, true)) {
                                return;
                            }
                        }
                    }
                    total += 1;
                    let rank = if needle.is_empty() || sort != Sort::Best { 0 } else { name_relevance(name, &needle) as u32 };
                    mine.push((rank + if d.flags & BULK != 0 { 3 } else { 0 }, name.chars().count() as u32, it));
                };
                // The folder itself counts as found by its own name and what its parent's path has.
                if d.parent != NONE {
                    let above = has[d.parent as usize] & all;
                    test(Item { dir: i as u32, file: NONE }, self.dir_name(d), above, 0);
                }
                let known = has[i] & all;
                for f in d.first..d.first + d.count {
                    test(Item { dir: i as u32, file: f }, self.file_name(d, f), known, unpack_size(self.files[f as usize].size));
                }
            }
            if total > 0 {
                first_ones(&mut mine);
                let mut g = hits.lock().unwrap_or_else(|e| e.into_inner());
                g.1 += total;
                g.0.append(&mut mine);
                // Only what can still be among the first is kept, however many there are.
                if g.0.len() >= limit.max(1024) * 4 {
                    first_ones(&mut g.0);
                }
            }
        });
        let (mut v, total) = hits.into_inner().unwrap_or_else(|e| e.into_inner());
        first_ones(&mut v);
        v.sort_unstable_by(&order);
        v.truncate(limit);
        Hits { items: v.into_iter().map(|h| h.2).collect(), total, complete: !late.into_inner() }
    }
}
