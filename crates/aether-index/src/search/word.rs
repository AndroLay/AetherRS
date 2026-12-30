//! One word to look for in a great many names.

use crate::fold::{fold, with};

/// So many letters are looked at together. The compiler makes one or two instructions of it, on Intel and on ARM.
const STEP: usize = 32;

/// A letter of the word that is looked for before the others.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Probe {
    at: usize,
    byte: u8,
    /// Makes a capital letter small, and leaves everything else as it is.
    small: u8,
}

impl Probe {
    fn is(self, byte: u8) -> bool {
        byte | self.small == self.byte
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    /// In the form `fold` gives.
    text: String,
    /// The two letters that are the rarest in names of files.
    probes: [Probe; 2],
}

impl Word {
    pub fn new(text: &str) -> Word {
        let text = fold(text).into_owned();
        let bytes = text.as_bytes();
        // Backwards, because of two that are equally rare `max_by_key` takes the last one.
        let rarest = |but: Option<usize>| (0..bytes.len()).rev().filter(|&i| Some(i) != but).max_by_key(|&i| rarity(bytes[i]));
        let probe = |i: usize| Probe { at: i, byte: bytes[i], small: if bytes[i].is_ascii_lowercase() { 0x20 } else { 0 } };
        let best = rarest(None);
        let first = best.map(probe).unwrap_or_default();
        let second = rarest(best).map_or(first, probe);
        Word { text, probes: [first, second] }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Is the word in the name? Capitals and accents make no difference.
    pub fn is_in(&self, name: &str) -> bool {
        if name.is_ascii() {
            // Folding a plain name gives a plain name, so it can't have a letter from another script.
            self.text.is_ascii() && self.is_in_folded(name)
        } else {
            with(name, |name| self.is_in_folded(name))
        }
    }

    /// The same for text that is plain or went through `fold`.
    pub(crate) fn is_in_folded(&self, text: &str) -> bool {
        let (text, word) = (text.as_bytes(), self.text.as_bytes());
        if word.is_empty() {
            return true;
        }
        if text.len() < word.len() {
            return false;
        }
        // Every place where the word may start.
        let starts = text.len() - word.len() + 1;
        let [p, q] = self.probes;
        let (a, b) = (&text[p.at..][..starts], &text[q.at..][..starts]);
        let here = |i: usize| p.is(a[i]) && q.is(b[i]) && text[i..i + word.len()].eq_ignore_ascii_case(word);
        let ((a, rest), (b, _)) = (a.as_chunks::<STEP>(), b.as_chunks::<STEP>());
        for (n, (a, b)) in a.iter().zip(b).enumerate() {
            // Without a way out in the middle, so that all are compared at once.
            let any = a.iter().zip(b).fold(false, |any, (&a, &b)| any | (p.is(a) & q.is(b)));
            if any && (n * STEP..(n + 1) * STEP).any(here) {
                return true;
            }
        }
        (starts - rest.len()..starts).any(here)
    }
}

/// How seldom a letter is in names of files. Only the order counts.
fn rarity(byte: u8) -> usize {
    const COMMON_FIRST: &[u8] = b"e a1o02irnt-_.sl3c456789dmupghbfyvkwxjzq";
    match byte {
        // Of a letter from another script the first byte says little, the last one much.
        0xC0.. => 0,
        0x80.. => COMMON_FIRST.len() / 2,
        _ => COMMON_FIRST.iter().position(|&c| c == byte).unwrap_or(COMMON_FIRST.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every piece of a text is found in it, wherever it is, and what isn't in it isn't.
    #[test]
    fn finds_what_a_plain_search_finds() {
        let long = "The Quick brown Fox_jumps-over 13 lazy dogs.TXT and then Quite a lot more, zzZz aaaaaaaab ДВА слова й日本";
        let folded = fold(long);
        let letters: Vec<char> = long.chars().collect();
        for from in 0..letters.len() {
            for len in 1..12.min(letters.len() - from + 1) {
                let piece: String = letters[from..from + len].iter().collect();
                assert!(Word::new(&piece).is_in(long), "{piece}");
                assert!(Word::new(&piece.to_uppercase()).is_in(long), "{piece}");
                // Backwards, with another letter, and in a text that stops short.
                for other in [piece.chars().rev().collect::<String>(), format!("{piece}q"), format!("@{piece}")] {
                    assert_eq!(Word::new(&other).is_in(long), folded.contains(&*fold(&other)), "{other}");
                }
                let short: String = letters[..from + len - 1].iter().collect();
                assert_eq!(Word::new(&piece).is_in(&short), fold(&short).contains(&*fold(&piece)), "{piece} in {short}");
            }
        }
    }

    #[test]
    fn signs_are_not_mistaken_for_letters() {
        // '@' and '`', '[' and '{' differ only in the bit that makes a letter small.
        assert!(!Word::new("a`b").is_in("A@B"));
        assert!(!Word::new("x{").is_in("X["));
        assert!(Word::new("x[1]").is_in("photo X[1].jpg"));
        assert!(!Word::new("0").is_in("\u{10}"));
        assert!(Word::new("").is_in(""));
        assert!(!Word::new("a").is_in(""));
        assert!(Word::new("café").is_in("CAFE.txt") && Word::new("cafe").is_in("Café.txt"));
    }
}
