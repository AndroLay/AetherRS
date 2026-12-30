//! Takes apart what somebody typed: words, "quoted phrases", -exceptions and filters.

use std::borrow::Cow;
use std::ops::Range;

use aether_core::few::SortFew;
use super::filter::{About, Cost, Filter, Want};
use super::keys::meant;
use super::word::Word;

/// More words than this are not looked at.
const MAX_WORDS: usize = 32;

/// What to look for, ready to compare with names.
#[derive(Debug, Default)]
pub struct Query {
    /// Each has to be in the name or in the name of a folder above it.
    words: Vec<Word>,
    /// The cheap ones first.
    filters: Vec<Filter>,
}

/// The answer of the filters.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Passed {
    Yes,
    No,
    /// The time was up before a filter that asks the disk.
    Late,
}

impl Query {
    pub fn parse(text: &str) -> Query {
        let mut out = Query::default();
        for (_, part) in parts(text) {
            let part = part.to_lowercase();
            let body = part.trim_start_matches(['-', '!']);
            let not = (part.len() - body.len()) % 2 == 1;
            // Where to look is decided by the window, not here.
            if body.is_empty() || body.starts_with("scope:") {
                continue;
            }
            if body.len() == part.len() && !body.contains([':', '*', '\\', '/']) {
                if out.words.len() < MAX_WORDS {
                    out.words.push(Word::new(body));
                }
                continue;
            }
            let tag = body.strip_prefix("tag:").map(str::trim).filter(|t| !t.is_empty());
            let want = if let Some(tag) = tag {
                Want::Tagged(crate::pcindex::tagged_paths(tag))
            } else if let Some(v) = body.strip_prefix("hidden:") {
                match v {
                    "only" | "yes" | "true" | "1" => Want::Hidden(true),
                    "no" | "false" | "0" => Want::Hidden(false),
                    // Still being typed: fits everything.
                    _ => continue,
                }
            } else {
                Want::parse(body)
            };
            // A file is read once, however many words are looked for in it.
            let words = out.filters.iter_mut().find_map(|f| match &mut f.want {
                Want::Content(words) if !f.not && !not => Some(words),
                _ => None,
            });
            match (words, want) {
                (Some(words), Want::Content(more)) => words.extend(more),
                (_, want) => out.filters.push(Filter { not, want }),
            }
        }
        out.filters.sort_few_by_key(Filter::cost);
        out
    }

    /// Nothing to look for: every name fits.
    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.filters.is_empty()
    }

    pub fn words(&self) -> &[Word] {
        &self.words
    }

    /// What the words are when they were typed with another keyboard layout than somebody thought. The filters stay.
    pub(crate) fn in_other_layouts(&self) -> Vec<(String, Query)> {
        let typed: Vec<&str> = self.words.iter().map(Word::as_str).collect();
        let words = |text: &str| text.split_whitespace().take(MAX_WORDS).map(Word::new).collect();
        meant(&typed.join(" ")).into_iter().map(|text| (text.clone(), Query { words: words(&text), filters: self.filters.clone() })).collect()
    }

    /// Which words are in the text, one bit each. Those in `known` are not looked for again.
    pub(crate) fn words_in(&self, text: &str, known: u64) -> u64 {
        self.words.iter().enumerate().filter(|(i, w)| known & (1 << i) == 0 && w.is_in(text)).fold(0, |all, (i, _)| all | 1 << i)
    }

    /// Does the text have all words that are not in `known`?
    pub(crate) fn has_words(&self, text: &str, known: u64) -> bool {
        self.words.iter().enumerate().all(|(i, w)| known & (1 << i) != 0 || w.is_in(text))
    }

    /// `has_words` for text that is plain or went through `fold`.
    pub(crate) fn has_words_folded(&self, text: &str, known: u64) -> bool {
        self.words.iter().enumerate().all(|(i, w)| known & (1 << i) != 0 || w.is_in_folded(text))
    }

    /// Does the file fit all filters? The words are not looked at. `dir` gives the path of its folder and is only asked when a
    /// filter needs it, `late` only before one that asks the disk.
    pub fn passes<'a>(&self, name: &str, about: About, dir: impl FnOnce() -> Cow<'a, str>, late: impl Fn() -> bool) -> Passed {
        let cheap = self.filters.partition_point(|f| f.cost() == Cost::Name);
        if !self.filters[..cheap].iter().all(|f| f.fits(name, "", &about, &late) == Some(true)) {
            return Passed::No;
        }
        if cheap == self.filters.len() {
            return Passed::Yes;
        }
        let dir = dir();
        for f in &self.filters[cheap..] {
            if f.cost() >= Cost::Disk && !f.is_known(&about) && late() {
                return Passed::Late;
            }
            match f.fits(name, &dir, &about, &late) {
                Some(true) => {}
                Some(false) => return Passed::No,
                None => return Passed::Late,
            }
        }
        Passed::Yes
    }
}

/// The filters in a text and where each is, to show them on their own and to take one out again.
pub fn filters_in(text: &str) -> Vec<(Range<usize>, String)> {
    const NAMES: [&str; 13] =
        ["ext", "folder", "in", "type", "is", "kind", "size", "modified", "date", "created", "content", "tag", "hidden"];
    let known = |part: &str| {
        let body = part.trim_start_matches(['-', '!']);
        let name = body.split(':').next().unwrap_or("");
        body.starts_with("*.") || (name.len() < body.len() && NAMES.contains(&name))
    };
    parts(text).into_iter().filter(|(_, part)| known(&part.to_lowercase())).collect()
}

/// The parts of a search and where each is in the text. Spaces divide, except inside quotes and in "date:this week".
fn parts(text: &str) -> Vec<(Range<usize>, String)> {
    let mut out: Vec<(Range<usize>, String)> = Vec::new();
    let mut part = String::new();
    let mut from = None;
    let mut quoted = false;
    for (at, c) in text.char_indices() {
        let end = if c == '"' {
            from.get_or_insert(at);
            quoted = !quoted;
            (!quoted).then_some(at + 1)
        } else if c.is_whitespace() && !quoted {
            Some(at)
        } else {
            from.get_or_insert(at);
            part.push(c);
            None
        };
        if let Some(end) = end {
            let start = from.take().unwrap_or(end);
            if !part.is_empty() {
                out.push((start..end, std::mem::take(&mut part)));
            }
        }
    }
    if !part.is_empty() {
        out.push((from.unwrap_or(0)..text.len(), part));
    }
    let is = |s: &str, all: &[&str]| all.iter().any(|a| s.eq_ignore_ascii_case(a));
    let mut i = 1;
    while i < out.len() {
        let open = out[i - 1].1.trim_start_matches(['-', '!']);
        if is(open, &["date:this", "modified:this", "created:this"]) && is(&out[i].1, &["week", "month", "year"]) {
            let (place, word) = out.remove(i);
            out[i - 1].0.end = place.end;
            out[i - 1].1 = format!("{} {word}", out[i - 1].1);
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(text: &str) -> Vec<String> {
        parts(text).into_iter().map(|p| p.1).collect()
    }

    #[test]
    fn words_in_the_text_are_looked_for_together() {
        let q = Query::parse("content:tax -content:draft content:\"two words\"");
        let wants: Vec<_> = q.filters.iter().map(|f| (f.not, &f.want)).collect();
        let words = |w: &[&str]| Want::Content(w.iter().map(|w| Word::new(w)).collect());
        assert_eq!(wants, [(false, &words(&["tax", "two words"])), (true, &words(&["draft"]))]);
    }

    #[test]
    fn text_is_cut_into_parts() {
        assert_eq!(cut("  report  2025 "), ["report", "2025"]);
        assert_eq!(cut("\"two words\" tag:\"My trip\" -\"old one\""), ["two words", "tag:My trip", "-old one"]);
        assert_eq!(cut("beach date:this week jpg"), ["beach", "date:this week", "jpg"]);
        assert_eq!(cut("Modified:This Month"), ["Modified:This Month"]);
        assert_eq!(cut("this week"), ["this", "week"]);
        assert_eq!(cut("\"not closed"), ["not closed"]);
        assert!(cut(" \"\" ").is_empty());
        for (place, part) in parts("a \"b c\" date:this year é ü") {
            let shown = &"a \"b c\" date:this year é ü"[place];
            assert_eq!(shown.trim_matches('"'), part);
        }
    }

    #[test]
    fn words_and_filters_are_told_apart() {
        let q = Query::parse("Résumé ext:PDF scope:pc -draft size:>1mb content:tax in:Work");
        assert_eq!(q.words(), [Word::new("resume")]);
        let cost: Vec<Cost> = q.filters.iter().map(Filter::cost).collect();
        assert_eq!(cost, [Cost::Name, Cost::Name, Cost::Path, Cost::Path, Cost::Read], "cheap ones first");
        assert!(Query::parse("  - scope:pc hidden:maybe").is_empty());
        assert_eq!(Query::parse(&"a ".repeat(99)).words().len(), MAX_WORDS);
    }

    #[test]
    fn filters_can_be_shown_and_taken_out() {
        let text = "beach -ext:png date:this week \"in:My files\" scope:pc 12:30";
        let found = filters_in(text);
        let shown: Vec<&str> = found.iter().map(|f| f.1.as_str()).collect();
        assert_eq!(shown, ["-ext:png", "date:this week", "in:My files"]);
        let mut left = text.to_string();
        left.replace_range(found[1].0.clone(), "");
        assert_eq!(cut(&left), ["beach", "-ext:png", "in:My files", "scope:pc", "12:30"]);
    }

    #[test]
    fn filters_look_at_name_folder_and_size() {
        let fits = |name: &str, dir: &'static str, size: u64, q: &str| {
            Query::parse(q).passes(name, About { size, ..Default::default() }, || Cow::Borrowed(dir), || false) == Passed::Yes
        };
        assert!(fits("main.rs", r"D:\Dev\AetherRS\src", 4096, "ext:rs folder:src"));
        assert!(!fits("main.rs", r"D:\Dev\AetherRS\docs", 4096, "ext:rs folder:src"));
        assert!(fits("video.mp4", r"C:\Users\Me\Videos", 25 << 20, "size:>10mb *.mp4"));
        assert!(!fits("clip.mp4", r"C:\Users\Me\Videos", 5 << 20, "size:>10mb *.mp4"));
        assert!(fits("note.txt", r"C:\Users\Me\Documents", 200 << 10, "size:<500kb"));
        assert!(!fits("note.txt", r"C:\Users\Me\Documents", 200 << 10, "size:>notanumber"));
    }

    #[test]
    fn filters_answer_without_asking_too_much() {
        let pass = |q: &str, late: bool| {
            Query::parse(q).passes("photo.jpg", About { size: 5000, ..Default::default() }, || Cow::Borrowed(r"C:\Trips\Bali"), move || late)
        };
        assert_eq!(pass("photo type:picture in:bali size:4kb..5kb", false), Passed::Yes);
        assert_eq!(pass("-ext:jpg", false), Passed::No);
        assert_eq!(pass("size:>many", false), Passed::No);
        assert_eq!(pass("-in:rome", false), Passed::Yes);
        assert_eq!(pass("in:rome modified:today", true), Passed::No, "the folder settles it, however late it is");
        assert_eq!(pass("in:bali modified:today", true), Passed::Late);
        let never = |_: ()| -> Cow<'static, str> { panic!("the folder isn't needed") };
        assert_eq!(Query::parse("ext:png in:x").passes("a.jpg", About::default(), || never(()), || false), Passed::No);
    }
}
