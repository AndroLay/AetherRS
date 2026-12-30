//! Which of two names fits a search better.

use super::word::Word;
use crate::query::name_relevance;

/// Lower is better. `bulk`: in a folder of caches, packages or programs, which come after everything else.
pub(crate) fn rank(name: &str, words: &[Word], bulk: bool) -> u32 {
    let fit = words.first().map_or(1, |w| name_relevance(name, w.as_str()) as u32);
    fit + if bulk { 3 } else { 0 }
}
