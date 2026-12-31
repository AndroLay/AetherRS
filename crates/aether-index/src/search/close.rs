//! Names that come close to what was typed: with a slip of the fingers, or by the first letters of their words.

use super::score::{ABOVE, WORD, word_starts};
use super::{Query, word::Word};
use crate::fold::with;

/// Longer words are only looked for as they are.
const LONGEST: usize = 32;

/// What was typed, prepared for looking for names that come close.
pub struct Close<'q> {
    words: Vec<CloseWord<'q>>,
}

struct CloseWord<'q> {
    word: &'q Word,
    letters: Vec<char>,
    /// So many letters may be wrong, missing, too many or in each other's place.
    slips: usize,
    /// With no more slips than that, one of these is in the name as it is.
    pieces: Vec<Word>,
    /// It may be the first letters of several words: "lkb" for "Laporan Keuangan Bulanan".
    short: bool,
}

impl<'q> Close<'q> {
    /// None when there is nothing to forgive: only filters, numbers and very short words.
    pub fn new(query: &'q Query) -> Option<Close<'q>> {
        let alone = query.words().len() == 1;
        let words: Vec<CloseWord> = query.words().iter().map(|w| CloseWord::new(w, alone)).collect();
        words.iter().any(|w| w.slips > 0 || w.short).then_some(Close { words })
    }

    /// Can one of these names come close? `names` is in the form for comparing. `known`: the words that the folder has.
    pub(crate) fn maybe(&self, names: &str, known: u64) -> bool {
        self.all(known, |w| w.short || w.word.is_in_folded(names) || w.pieces.iter().any(|p| p.is_in_folded(names)))
    }

    /// How close the name comes, on the scale of `rank`: after every name that has the words, before the caches. The first
    /// letters of its words are no slip: "oc" means "Org chart" more than "Documents".
    /// None when it doesn't.
    pub(crate) fn rank(&self, name: &str, known: u64) -> Option<u32> {
        with(name, |folded| {
            let written = if name.is_ascii() { name } else { folded };
            let (mut slips, mut short) = (0, false);
            let fits = self.all(known, |w| {
                let far = if w.word.is_in_folded(folded) { Some(0) } else { w.far(written, folded) };
                match far {
                    Some(0) => short |= !w.word.is_in_folded(folded),
                    Some(n) => slips += n,
                    None => return false,
                }
                true
            });
            fits.then_some(if short { WORD } else { ABOVE * self.words.len() as u32 + slips as u32 })
        })
    }

    fn all(&self, known: u64, mut f: impl FnMut(&CloseWord) -> bool) -> bool {
        self.words.iter().enumerate().all(|(i, w)| known & (1 << i) != 0 || f(w))
    }
}

impl<'q> CloseWord<'q> {
    fn new(word: &'q Word, alone: bool) -> CloseWord<'q> {
        let letters: Vec<char> = word.as_str().chars().collect();
        // 2024 is no slip for 2025.
        let plain = letters.iter().all(|c| c.is_alphabetic());
        let slips = match letters.len() {
            4..=7 if plain => 1,
            8..=LONGEST if plain => 2,
            _ => 0,
        };
        CloseWord { word, slips, pieces: pieces(&letters, slips), short: alone && plain && (2..=6).contains(&letters.len()), letters }
    }

    fn far(&self, written: &str, folded: &str) -> Option<usize> {
        if self.short && self.shortens(written, folded) {
            return Some(0);
        }
        if !self.pieces.iter().any(|p| p.is_in_folded(folded)) {
            return None;
        }
        let starts = folded.char_indices().filter(|&(at, _)| at == 0 || word_starts(written, at));
        starts.filter_map(|(at, _)| slips(&self.letters, &folded[at..], self.slips)).min()
    }

    /// Does every letter start a word of the name, or follow the letter before it? The words are in the same order, and
    /// some may be left out.
    fn shortens(&self, written: &str, folded: &str) -> bool {
        let starts = |at: usize| at == 0 || word_starts(written, at);
        let first = self.letters[0];
        if !folded.char_indices().any(|(at, c)| c == first && starts(at)) {
            return false;
        }
        let name: Vec<(usize, char)> = folded.char_indices().collect();
        // Where in the name the letters up to now can end.
        let mut ends: Vec<bool> = name.iter().map(|&(at, c)| c == first && starts(at)).collect();
        for &letter in &self.letters[1..] {
            let (mut before, mut last) = (false, false);
            for (i, &(at, c)) in name.iter().enumerate() {
                let here = c == letter && (last || (before && starts(at)));
                last = std::mem::replace(&mut ends[i], here);
                before |= last;
            }
        }
        ends.contains(&true)
    }
}

/// Cuts the word into one piece more than there may be slips, so that one piece stays whole. Two letters that changed places
/// where two pieces meet would spoil both, so there are more pieces for each of these places, with the letters changed.
fn pieces(letters: &[char], slips: usize) -> Vec<Word> {
    if slips == 0 {
        return Vec::new();
    }
    let word = |c: &[char]| Word::new(&c.iter().collect::<String>());
    let edge = |i: usize| letters.len() * i / (slips + 1);
    let mut out: Vec<Word> = (0..=slips).map(|i| word(&letters[edge(i)..edge(i + 1)])).collect();
    for i in 1..=slips {
        let (from, cut) = (edge(i - 1), edge(i));
        // The place in the first piece, and the one in the second whose letter comes there.
        for (at, other) in [(cut - 1, cut), (cut - 1, cut + 1), (cut.wrapping_sub(2), cut)] {
            if (from..cut).contains(&at) && other < letters.len() {
                let mut changed = letters[from..cut].to_vec();
                changed[at - from] = letters[other];
                out.push(word(&changed));
            }
        }
    }
    out
}

/// How many slips make `word` out of the beginning of `text`; None for more than `most`. A slip is a wrong letter, a missing
/// one, one too many, or two that changed places, next to each other or around one: "recepi".
fn slips(word: &[char], text: &str, most: usize) -> Option<usize> {
    let n = word.len();
    // One line per letter of the text: what the first 0, 1, 2... letters of the word cost up to there.
    let mut line: [usize; LONGEST + 1] = std::array::from_fn(|i| i);
    // The lines before it, and the letters of the text they are for.
    let (mut above, mut higher) = (line, line);
    let (mut last, mut second) = ('\0', '\0');
    let mut best = line[n];
    for (row, c) in text.chars().take(n + most).enumerate() {
        let mut next = [row + 1; LONGEST + 1];
        for i in 1..=n {
            let same = usize::from(word[i - 1] != c);
            next[i] = (line[i - 1] + same).min(line[i] + 1).min(next[i - 1] + 1);
            if row > 0 && i > 1 && word[i - 1] == last && word[i - 2] == c {
                next[i] = next[i].min(above[i - 2] + 1);
            }
            if row > 1 && i > 2 && word[i - 1] == second && word[i - 2] == last && word[i - 3] == c {
                next[i] = next[i].min(higher[i - 3] + 1);
            }
        }
        (higher, above, line) = (above, line, next);
        (second, last) = (last, c);
        best = best.min(line[n]);
        if line[..=n].iter().min().is_some_and(|&m| m > most) {
            break;
        }
    }
    (best <= most).then_some(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rank(typed: &str, name: &str) -> Option<u32> {
        let query = Query::parse(typed);
        let close = Close::new(&query)?;
        let rank = close.rank(name, 0);
        assert!(rank.is_none() || close.maybe(&crate::fold::fold(name), 0), "{typed:?} {name:?}: the first look must not miss it");
        rank
    }

    #[test]
    fn slips_of_the_fingers_are_forgiven() {
        for (typed, name) in [
            ("laporna", "Laporan.docx"),
            ("lapran", "Laporan.docx"),
            ("recepi", "Recipe apple pie.docx"),
            ("lopaan", "Lapoan.docx"),
            ("lapporan", "Data Laporan.docx"),
            ("keuagnan", "Laporan Keuangan.xlsx"),
            ("weathr", "myWeatherService.ts"),
            ("résumee", "Resume.pdf"),
            ("calclatr", "Calculator.exe"),
            ("anggaran belanaj", "Anggaran Belanja 2025.xlsx"),
        ] {
            assert!(rank(typed, name).is_some(), "{typed:?} finds {name:?}");
        }
        for (typed, name) in [("2025", "2024.pdf"), ("not", "nut.txt"), ("paint", "Planet.txt"), ("temple", "contemplate.txt"), ("laporan", "report.pdf")] {
            assert!(rank(typed, name).is_none(), "{typed:?} doesn't find {name:?}");
        }
        assert!(rank("budgett", "Budget.xlsx") < rank("calclatr", "Calculator.exe"), "fewer slips first");
    }

    #[test]
    fn the_first_letters_of_the_words_find_a_name() {
        for (typed, name) in [
            ("lkb", "Laporan Keuangan Bulanan.xlsx"),
            ("lb", "Laporan Keuangan Bulanan.xlsx"),
            ("lapkeu", "Laporan Keuangan Bulanan.xlsx"),
            ("mrd", "MyReportDraft.docx"),
            ("отг", "Отчёт за год.docx"),
        ] {
            assert!(rank(typed, name).is_some(), "{typed:?} finds {name:?}");
        }
        for (typed, name) in [("kl", "Laporan Keuangan.xlsx"), ("lkx", "Laporan Keuangan.docx"), ("lr", "Laporan.docx")] {
            assert!(rank(typed, name).is_none(), "{typed:?} doesn't find {name:?}");
        }
    }

    /// Every way to slip once or twice in some words.
    #[test]
    fn the_pieces_miss_nothing() {
        fn slip(word: &str) -> Vec<String> {
            let w: Vec<char> = word.chars().collect();
            let mut out = Vec::new();
            for i in 0..=w.len() {
                for c in ['x', 'a'] {
                    let mut v = w.clone();
                    v.insert(i, c);
                    out.push(v);
                    if i < w.len() {
                        let mut v = w.clone();
                        v[i] = c;
                        out.push(v);
                    }
                }
                if i < w.len() {
                    let mut v = w.clone();
                    v.remove(i);
                    out.push(v);
                }
                if i + 1 < w.len() {
                    let mut v = w.clone();
                    v.swap(i, i + 1);
                    out.push(v);
                }
            }
            out.into_iter().map(|v| v.into_iter().collect()).collect()
        }
        for word in ["note", "budget", "laporan"] {
            for name in slip(word) {
                assert!(rank(word, &name).is_some() || name.contains(word), "{word} {name}");
            }
        }
        let word: Vec<char> = "keuangan".chars().collect();
        for name in slip("keuangan").iter().flat_map(|w| slip(w)) {
            assert_eq!(rank("keuangan", &name).is_some(), slips(&word, &name, 2).is_some(), "{name}");
        }
    }
}
