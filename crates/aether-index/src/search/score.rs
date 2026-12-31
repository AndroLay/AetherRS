//! Which of two names fits a search better.

use super::word::Word;
use crate::fold::with;

/// How well one word fits: at the start of the name, at the start of a word in it, in the middle, or only in a folder above it.
const START: u32 = 1;
pub(super) const WORD: u32 = 2;
const MIDDLE: u32 = 3;
pub(super) const ABOVE: u32 = 4;

/// Lower is better, and 0 is the name itself, with or without what comes after its last dot. Every word counts. Words that stand next
/// to each other in the name as they were typed count a little more. `bulk`: in a folder of caches, packages or programs.
pub fn rank(name: &str, words: &[Word], bulk: bool) -> u32 {
    let fit = if words.is_empty() { START } else { with(name, |folded| fit(name, folded, words)) };
    fit + if bulk { behind(words) } else { 0 }
}

/// The added rank of a name in a folder of caches, packages or programs.
pub fn behind(words: &[Word]) -> u32 {
    MIDDLE * words.len() as u32 + 1
}

/// Is this the rank of a name where every word starts a word of the name?
pub fn good(rank: u32, words: &[Word]) -> bool {
    rank <= WORD * words.len() as u32
}

/// Does a word start at `at` in `name`? After a space, a dash and the like, where digits and letters meet, and where a
/// capital letter shows it: "MyReport2025" has the words My, Report and 2025, "HTTPServer" has HTTP and Server.
pub fn word_starts(name: &str, at: usize) -> bool {
    let (Some(before), mut rest) = (name[..at].chars().next_back(), name[at..].chars()) else { return true };
    let Some(here) = rest.next().filter(|c| c.is_alphanumeric()) else { return false };
    if !before.is_alphanumeric() || before.is_numeric() != here.is_numeric() {
        return true;
    }
    here.is_uppercase() && (before.is_lowercase() || rest.next().is_some_and(char::is_lowercase))
}

/// `written`: the name with its capital letters. `name`: the same in the form for comparing.
fn fit(written: &str, name: &str, words: &[Word]) -> u32 {
    // Letters with accents can take another number of bytes; then only `name` has the right places.
    let written = if written.is_ascii() { written } else { name };
    let place = |at: usize| match at {
        0 => START,
        at if word_starts(written, at) => WORD,
        _ => MIDDLE,
    };
    let (mut sum, mut from, mut near) = (0, None, true);
    let mut end: Option<usize> = None;
    for word in words {
        let best = name.match_indices(word.as_str()).map(|(at, _)| (place(at), at)).min();
        sum += best.map_or(ABOVE, |b| b.0);
        let at = best.map(|b| b.1);
        if from.is_none() {
            from = Some(at);
        } else {
            // One character is between them, a space or a dash, or none in "Report2025".
            near &= at.zip(end).is_some_and(|(at, end)| match name.get(end..at).map(|gap| gap.chars().count()) {
                Some(0) => place(at) == WORD,
                between => between == Some(1),
            });
        }
        end = at.map(|at| at + word.as_str().len());
    }
    let whole = near && from == Some(Some(0)) && end.is_some_and(|end| end == name.len() || name.rfind('.') == Some(end));
    if whole { 0 } else { sum + u32::from(!near) }
}
