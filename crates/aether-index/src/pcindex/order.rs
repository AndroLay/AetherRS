//! The order of the folders: each one is followed by everything inside it.
//!
//! So a folder with all that is below it is one range of numbers. "In this folder" looks only at this range, and a path is
//! followed from folder to folder without reading all the others.

use std::ops::Range;
use std::sync::OnceLock;

use super::{Dir, Index, NONE};

/// For `depth_first`: this folder is left out, with everything inside it.
pub(super) const GONE: u32 = NONE - 1;

/// For each folder, the number after the last one inside it. Worked out when it is first needed.
#[derive(Default, Debug)]
pub(super) struct Ends(OnceLock<Vec<u32>>);

/// The numbers of all folders in the new order, from the parent of each. Folders next to each other stay in their order.
pub(super) fn depth_first(parents: &[u32]) -> Vec<u32> {
    let (mut root, mut first, mut next) = (NONE, vec![NONE; parents.len()], vec![NONE; parents.len()]);
    for (i, &p) in parents.iter().enumerate().rev() {
        let before = match p {
            GONE => continue,
            NONE => &mut root,
            p => &mut first[p as usize],
        };
        next[i] = std::mem::replace(before, i as u32);
    }
    let mut out = Vec::with_capacity(parents.len());
    let mut todo = vec![root];
    while let Some(i) = todo.pop() {
        if i != NONE {
            out.push(i);
            todo.extend([next[i as usize], first[i as usize]]);
        }
    }
    out
}

impl Index {
    /// The same list in this order. Lists of earlier versions had another one.
    pub(super) fn in_order(self) -> Index {
        let parents: Vec<u32> = self.dirs.iter().map(|d| d.parent).collect();
        let order = depth_first(&parents);
        if order.iter().enumerate().all(|(at, &i)| at == i as usize) {
            return self;
        }
        let mut out = self.with_same_base(self.drives.clone());
        let mut to = vec![NONE; self.dirs.len()];
        for i in order {
            let d: &Dir = &self.dirs[i as usize];
            to[i as usize] = out.dirs.len() as u32;
            out.take(&self, d, if d.parent == NONE { NONE } else { to[d.parent as usize] });
        }
        out
    }

    /// The folder and everything inside it.
    pub(super) fn below(&self, dir: u32) -> Range<u32> {
        let ends = self.ends.0.get_or_init(|| {
            let mut ends: Vec<u32> = (1..=self.dirs.len() as u32).collect();
            for (i, d) in self.dirs.iter().enumerate().rev().filter(|(_, d)| d.parent != NONE) {
                ends[d.parent as usize] = ends[d.parent as usize].max(ends[i]);
            }
            ends
        });
        dir..ends[dir as usize]
    }

    /// The folders directly in `dir`.
    pub(super) fn folders_in(&self, dir: u32) -> impl Iterator<Item = u32> + '_ {
        let Range { start, end } = self.below(dir);
        // `successors` asks for the next one early, so the number after the last must not be asked for.
        let inside = move |i: &u32| *i < end;
        std::iter::successors(Some(start + 1).filter(inside), move |&i| Some(self.below(i).end).filter(inside))
    }

    /// Everything in these folders, without looking anywhere twice. No folders: the whole list.
    pub(super) fn ranges(&self, under: &[u32]) -> Vec<Range<u32>> {
        let all = self.dirs.len() as u32;
        if under.is_empty() {
            return std::iter::once(0..all).collect();
        }
        let mut under: Vec<u32> = under.iter().copied().filter(|&i| i < all).collect();
        under.sort_unstable();
        let mut out: Vec<Range<u32>> = Vec::new();
        for i in under {
            if out.last().is_none_or(|r| r.end <= i) {
                out.push(self.below(i));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::read::Listing;
    use super::*;

    #[test]
    fn every_folder_is_followed_by_what_is_in_it() {
        // 0 has 2 and 3, 2 has 4, 1 has 5 and 6, and 6 (left out) has 7.
        assert_eq!(depth_first(&[NONE, NONE, 0, 0, 2, 1, GONE, 6]), [0, 2, 4, 3, 1, 5]);
        assert!(depth_first(&[]).is_empty());
    }

    #[test]
    fn a_folder_is_one_range() {
        let mut i = Index::default();
        for (parent, name) in [(NONE, "C:"), (NONE, "D:"), (0, "a"), (0, "b"), (2, "deep"), (1, "a"), (4, "er")] {
            i.push(parent, name, 0, &Listing::default());
        }
        let i = i.in_order();
        assert!(i.sound());
        let at = |p: &str| i.dir_of(std::path::Path::new(p)).unwrap();
        assert_eq!(i.dir_path(at("c:\\A\\deep\\ER")), "C:\\a\\deep\\er");
        assert_eq!(i.below(at("C:\\a")).len(), 3);
        assert_eq!(i.folders_in(at("C:")).map(|d| i.dir_path(d)).collect::<Vec<_>>(), ["C:\\a", "C:\\b"]);
        // The last folder of the list has nothing after it.
        assert_eq!(i.folders_in(i.dirs.len() as u32 - 1).count(), 0);
        assert_eq!(i.folders_in(at("D:")).count(), 1);
        assert_eq!(i.ranges(&[at("C:\\a\\deep"), at("C:\\a"), at("D:"), NONE]), [i.below(at("C:\\a")), i.below(at("D:"))]);
        assert!(i.ranges(&[]).into_iter().eq(std::iter::once(0..7)));
    }
}
