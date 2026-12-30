//! Which of two names fits a search better.

use super::word::Word;
use crate::fold::with;

/// How well one word fits: at the start of the name, at the start of a word in it, in the middle, or only in a folder above it.
const START: u32 = 1;
const WORD: u32 = 2;
const MIDDLE: u32 = 3;
const ABOVE: u32 = 4;

/// Lower is better, and 0 is the name itself, with or without what comes after its last dot. Every word counts. Words that stand next
/// to each other in the name as they were typed count a little more. `bulk`: in a folder of caches, packages or programs.
pub fn rank(name: &str, words: &[Word], bulk: bool) -> u32 {
    let step = MIDDLE * words.len() as u32 + 1;
    let fit = if words.is_empty() { START } else { with(name, |name| fit(name, words)) };
    fit + if bulk { step } else { 0 }
}

fn fit(name: &str, words: &[Word]) -> u32 {
    let place = |at: usize| match name[..at].chars().next_back() {
        None => START,
        Some(c) if c.is_alphanumeric() => MIDDLE,
        Some(_) => WORD,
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
            // One character is between them, a space or a dash.
            near &= at.zip(end).is_some_and(|(at, end)| name.get(end..at).is_some_and(|gap| gap.chars().count() == 1));
        }
        end = at.map(|at| at + word.as_str().len());
    }
    let whole = near && from == Some(Some(0)) && end.is_some_and(|end| end == name.len() || name.rfind('.') == Some(end));
    if whole { 0 } else { sum + u32::from(!near) }
}
