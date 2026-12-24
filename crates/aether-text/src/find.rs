//! Find and replace (Ctrl+F / Ctrl+H): the query, the replacement, the matches and the current match. Matching
//! ignores case, works per line, and matches don't overlap. Positions are `Pos` (byte columns).
#![allow(dead_code)]

use crate::buffer::Pos;

/// The state of the search bar. `refresh` finds the matches again when the query or the text changed.
#[derive(Default)]
pub struct Find {
    /// The search bar is open.
    pub open: bool,
    /// The replace row is open too.
    pub replace: bool,
    /// Focus is in the replace field, not in the query.
    pub focus_repl: bool,
    /// Match case, and whole words only.
    pub case: bool,
    pub word: bool,
    pub query: String,
    pub repl: String,
    /// Matches from top to bottom as (start, end exclusive).
    pub matches: Vec<(Pos, Pos)>,
    /// Index of the current match in `matches`.
    pub cur: usize,
    /// The buffer's version when `matches` was last worked out.
    pub ver: u64,
    /// Has to be worked out again on the next use.
    pub stale: bool,
}

impl Find {
    pub fn new() -> Find {
        Find::default()
    }

    /// Ctrl+F: opens the bar with focus in the query.
    pub fn open_find(&mut self) {
        self.open = true;
        self.focus_repl = false;
        self.stale = true;
    }

    /// Ctrl+H: opens the bar with the replace row.
    pub fn open_replace(&mut self) {
        self.open_find();
        self.replace = true;
    }

    /// Closes the bar and drops the results.
    pub fn close(&mut self) {
        self.open = false;
        self.replace = false;
        self.focus_repl = false;
        self.matches.clear();
        self.cur = 0;
        self.stale = true;
    }

    /// Shows or hides the replace row.
    pub fn toggle_replace(&mut self) {
        self.replace = !self.replace;
        self.focus_repl = false;
    }

    /// Tab: moves focus between query and replacement. Only when the replace row is open.
    pub fn switch_field(&mut self) {
        if self.replace {
            self.focus_repl = !self.focus_repl;
        }
    }

    /// Marks the results as old. Called when the tab changes.
    pub fn mark_stale(&mut self) {
        self.stale = true;
    }

    /// Finds the matches again when they are stale or the buffer changed.
    pub fn refresh(&mut self, lines: &[String], ver: u64) {
        if !self.stale && self.ver == ver {
            return;
        }
        self.matches = find_all(lines, &self.query, self.case, self.word);
        if self.cur >= self.matches.len() {
            self.cur = 0;
        }
        self.ver = ver;
        self.stale = false;
    }

    /// Picks the first match at or after `caret`; the very first one when there is none.
    pub fn first_from(&mut self, caret: Pos) {
        self.cur = self.matches.iter().position(|&(s, _)| s >= caret).unwrap_or(0);
    }

    /// Goes to the next (`fwd`) or previous match, wrapping around at the ends.
    pub fn step(&mut self, fwd: bool) {
        let n = self.matches.len();
        if n > 0 {
            self.cur = if fwd {
                (self.cur + 1) % n
            } else {
                (self.cur + n - 1) % n
            };
        }
    }

    /// The current match, if any.
    pub fn current(&self) -> Option<(Pos, Pos)> {
        self.matches.get(self.cur).copied()
    }

    /// Inserts typed or pasted text into the focused field. Control characters are dropped. True when the query
    /// changed.
    pub fn insert(&mut self, s: &str) -> bool {
        let clean: String = s.chars().filter(|c| !c.is_control()).collect();
        if clean.is_empty() {
            false
        } else if self.focus_repl {
            self.repl.push_str(&clean);
            false
        } else {
            self.query.push_str(&clean);
            self.stale = true;
            true
        }
    }

    /// Backspace in the focused field. True when the query changed.
    pub fn backspace(&mut self) -> bool {
        if self.focus_repl {
            self.repl.pop();
            false
        } else if self.query.pop().is_some() {
            self.stale = true;
            true
        } else {
            false
        }
    }

    /// The result label: "2 of 5", "No results", or nothing for an empty query.
    pub fn count_label(&self) -> String {
        if self.query.is_empty() {
            String::new()
        } else if self.matches.is_empty() {
            "No results".to_string()
        } else {
            format!("{} of {}", self.cur + 1, self.matches.len())
        }
    }
}

/// Every match of `want` in `lines`. Ignores case, per line, without overlaps.
pub fn find_all(lines: &[String], want: &str, case: bool, word: bool) -> Vec<(Pos, Pos)> {
    let fold = |c: char| if case { c } else { lower(c) };
    let needle: Vec<char> = want.chars().map(fold).collect();
    let in_word = |c: Option<&(usize, char)>| c.is_some_and(|c| c.1.is_alphanumeric() || c.1 == '_');
    let mut out = Vec::new();
    if needle.is_empty() {
        return out;
    }
    for (li, line) in lines.iter().enumerate() {
        // Byte offset and lower-case form of every character of the line.
        let hay: Vec<(usize, char)> = line.char_indices().map(|(i, c)| (i, fold(c))).collect();
        let mut i = 0;
        while i + needle.len() <= hay.len() {
            let hit = hay[i..i + needle.len()]
                .iter()
                .zip(&needle)
                .all(|(h, &n)| h.1 == n);
            // A whole word has no letter, digit or _ touching it on either side.
            let last = i + needle.len();
            let joined = (i > 0 && in_word(hay.get(i - 1)) && in_word(hay.get(i))) || (in_word(hay.get(last - 1)) && in_word(hay.get(last)));
            let hit = hit && !(word && joined);
            if hit {
                let end = hay.get(i + needle.len()).map_or(line.len(), |h| h.0);
                out.push((Pos::new(li, hay[i].0), Pos::new(li, end)));
                i += needle.len();
            } else {
                i += 1;
            }
        }
    }
    out
}

/// Lower case of one character. Expansions to several characters are not used.
fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_and_whole_words() {
        let l: Vec<String> = ["Cat cat concat", "cat_1 (CAT) c\u{e4}t"].map(String::from).to_vec();
        let n = |q: &str, case, word| find_all(&l, q, case, word).len();
        assert_eq!((n("cat", false, false), n("cat", true, false)), (5, 3));
        assert_eq!((n("cat", false, true), n("cat", true, true), n("Cat", true, true)), (3, 1, 1));
        assert_eq!(n("(CAT)", true, true), 1);
        assert_eq!(n("", false, false), 0);
        assert_eq!(find_all(&l, "\u{c4}T", false, false), [(Pos::new(1, 13), Pos::new(1, 16))]);
    }
}
