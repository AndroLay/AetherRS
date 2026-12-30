//! The names of folders that have capitals or accents outside plain Latin, once more in the form they are compared in.
//!
//! Folding a name for every letter that is typed is the slow part of a search for people whose names aren't in English. Most folders
//! need no copy, so there is none for them.

use std::sync::OnceLock;

use super::{Index, NONE};
use crate::fold::fold;

#[derive(Default, Debug)]
pub(super) struct Plain(OnceLock<Copies>);

#[derive(Default, Debug)]
struct Copies {
    /// For each folder, where its names are in `spans`, or NONE.
    at: Vec<u32>,
    spans: Vec<(u32, u32)>,
    pool: String,
}

impl Index {
    /// All names of a folder in one text to look for words in: its own and those of its files.
    pub(super) fn names_of(&self, dir: u32) -> &str {
        let copies = self.plain.0.get_or_init(|| self.copies());
        match copies.spans.get(copies.at[dir as usize] as usize) {
            Some(&(from, to)) => &copies.pool[from as usize..to as usize],
            None => self.text_of(dir),
        }
    }

    /// As they are written.
    fn text_of(&self, dir: u32) -> &str {
        let d = &self.dirs[dir as usize];
        let end = if d.count == 0 { d.name + d.len } else { self.files[(d.first + d.count) as usize - 1].end };
        &self.pool[d.name as usize..end as usize]
    }

    fn copies(&self) -> Copies {
        let mut out = Copies { at: vec![NONE; self.dirs.len()], ..Default::default() };
        for (i, d) in self.dirs.iter().enumerate() {
            if self.text_of(i as u32).is_ascii() {
                continue;
            }
            let from = out.pool.len() as u32;
            // One by one: a name that starts with an accent must not change the one before it.
            out.pool.push_str(&fold(self.dir_name(d)));
            for f in d.first..d.first + d.count {
                out.pool.push_str(&fold(self.file_name(d, f)));
            }
            out.at[i] = out.spans.len() as u32;
            out.spans.push((from, out.pool.len() as u32));
        }
        out
    }
}
