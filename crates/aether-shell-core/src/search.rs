//! Search with scores for the Start menu. Positions and limits count UTF-16 units. A `&str` is only used up to its
//! first NUL.


pub const W12_SEARCH_QUERY_MAX: i32 = 63;
pub const W12_SEARCH_MAX_WORDS: i32 = 32;

const QUERY_UNITS: usize = W12_SEARCH_QUERY_MAX as usize + 1;
const WORD_SLOTS: usize = W12_SEARCH_MAX_WORDS as usize;
const NAME_MAX: usize = 159; // the same as the name limit of StScore
const INITIALS_MAX: usize = 39;
const NO_POS: i32 = -1;
const SPACE: u16 = 0x20;

/// One search result. `reference` says which item it is; `match_pos`/`match_len` say what matched.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct W12SearchHit {
    pub kind: i32,
    pub reference: i32,
    pub score: i32,
    pub match_pos: i32,
    pub match_len: i32,
    pub order: i32,
}

/// A prepared query. Only the first `length` units of `lower` are filled. `words` holds the range (start, length) of
/// every word in `lower`, at most 32.
#[derive(Clone, Copy, Debug)]
pub struct W12SearchQuery {
    pub lower: [u16; QUERY_UNITS],
    pub words: [(usize, usize); WORD_SLOTS],
    pub length: i32,
    pub word_count: i32,
}

impl Default for W12SearchQuery {
    fn default() -> Self {
        Self {
            lower: [0; QUERY_UNITS],
            words: [(0, 0); WORD_SLOTS],
            length: 0,
            word_count: 0,
        }
    }
}

/// What is kept of an item for searching.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct W12SearchFields {
    /// The name in lower case, at most 159 units.
    pub lower: Vec<u16>,
    /// The first letters of its words, at most 39 units.
    pub initials: Vec<u16>,
}

/// Characters that separate words.
fn is_sep(c: u16) -> bool {
    c < 128 && matches!(c as u8, b' ' | b'-' | b'_' | b'.' | b'(' | b'/' | b'&')
}

/// ASCII whitespace.
fn is_space(c: u16) -> bool {
    c < 128 && matches!(c as u8, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r')
}

/// The UTF-16 units of `s` up to the first NUL, at most `max`.
fn units_until_nul(s: &str, max: usize) -> Vec<u16> {
    s.encode_utf16().take_while(|&c| c != 0).take(max).collect()
}

/// Cuts a slice at its first NUL.
fn until_nul(s: &[u16]) -> &[u16] {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    &s[..end]
}

/// Finds `needle` in `hay`. An empty needle always matches at 0.
fn find_sub(hay: &[u16], needle: &[u16]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    if needle.len() > hay.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Lowercase and without accents: the form names and queries are compared in.
pub use aether_index::fold::fold_units as fold_name;

/// The higher score wins; on a tie the smaller `order` wins.
fn better(a: &W12SearchHit, b: &W12SearchHit) -> bool {
    if a.score != b.score {
        a.score > b.score
    } else {
        a.order < b.order
    }
}

/// The opposite of `better`.
fn worse(a: &W12SearchHit, b: &W12SearchHit) -> bool {
    if a.score != b.score {
        a.score < b.score
    } else {
        a.order > b.order
    }
}

/// `None` when the name is empty.
pub fn w12_search_build_fields(name: &str) -> Option<W12SearchFields> {
    let written = units_until_nul(name, NAME_MAX);
    if written.is_empty() {
        return None;
    }
    let lower = fold_name(&written).into_owned();
    // "OneDrive" and "PowerToys" are two words as well: od, pt.
    let ascii = name.is_ascii();
    let starts = |i: usize| i == 0 || is_sep(lower[i - 1]) || (ascii && aether_index::search::word_starts(name, i));
    let initials: Vec<u16> =
        lower.iter().enumerate().filter(|&(i, &c)| !is_sep(c) && starts(i)).map(|(_, &c)| c).take(INITIALS_MAX).collect();
    Some(W12SearchFields { lower, initials })
}

/// An empty `query` gives an empty query.
pub fn w12_search_make_query(query: &str, out: &mut W12SearchQuery) {
    *out = W12SearchQuery::default();
    let units = units_until_nul(query, W12_SEARCH_QUERY_MAX as usize);
    let units = fold_name(&units);
    // Some letters become two ("ß").
    let n = units.len().min(W12_SEARCH_QUERY_MAX as usize);
    out.lower[..n].copy_from_slice(&units[..n]);
    out.length = n as i32;

    // Words are separated by spaces; no empty words; at most 32.
    let mut word_count = 0usize;
    let mut start: Option<usize> = None;
    for i in 0..=n {
        if i == n || out.lower[i] == SPACE {
            if let Some(s) = start.take() {
                out.words[word_count] = (s, i - s);
                word_count += 1;
            }
        } else if start.is_none() && word_count < WORD_SLOTS {
            start = Some(i);
        }
    }
    out.word_count = word_count as i32;
}

/// The scoring itself: gives (score, match position; -1 when there is none).
fn score_inner(name: &[u16], initials: &[u16], q: Option<&W12SearchQuery>) -> (i32, i32) {
    let Some(q) = q else {
        return (0, NO_POS);
    };
    let name = until_nul(name);
    if q.length <= 0 || name.is_empty() {
        return (0, NO_POS);
    }
    let qn = q.length as usize;
    let lower = &q.lower[..qn];
    let nl = name.len();
    if name == lower {
        return (1000, 0);
    }
    if nl >= qn && &name[..qn] == lower {
        return (900 - nl.min(60) as i32, 0);
    }
    for i in 1..nl {
        if is_sep(name[i - 1]) && !is_sep(name[i]) && name[i..].starts_with(lower) {
            return (750 - i.min(60) as i32, i as i32);
        }
    }
    let initials = until_nul(initials);
    if qn >= 2 && initials.starts_with(lower) {
        return (650, NO_POS);
    }
    if lower.contains(&SPACE) && q.word_count > 0 {
        let words = q.words[..q.word_count as usize].iter().map(|&(start, len)| &q.lower[start..start + len]);
        // Every word has to be there. Those that start a word of the name count more, up to just below the initials.
        let places: Option<Vec<bool>> = words
            .map(|word| {
                let starts = (0..nl).any(|i| (i == 0 || is_sep(name[i - 1])) && name[i..].starts_with(word));
                (starts || find_sub(name, word).is_some()).then_some(starts)
            })
            .collect();
        if let Some(places) = places {
            let starts = places.iter().filter(|&&s| s).count();
            return (500 + (140 * starts / places.len()) as i32, NO_POS);
        }
    }
    match find_sub(name, lower) {
        Some(p) => (400 - p.min(60) as i32, p as i32),
        None => (0, NO_POS),
    }
}

/// `name` and `initials` come from `w12_search_build_fields`. `match_pos` becomes -1 without a position; `match_len`
/// becomes the query's length (0 when `q` is None).
pub fn w12_search_score(
    name: &[u16],
    initials: &[u16],
    q: Option<&W12SearchQuery>,
    match_pos: Option<&mut i32>,
    match_len: Option<&mut i32>,
) -> i32 {
    let (score, pos) = score_inner(name, initials, q);
    if let Some(p) = match_pos {
        *p = pos;
    }
    if let Some(l) = match_len {
        *l = q.map_or(0, |q| q.length);
    }
    score
}

/// A min-heap (worst result at the root) of capacity `heap.len()`. `count` is the number of filled elements, clamped
/// to [0, heap.len()]; nothing happens when `count` or `candidate` is `None`.
pub fn w12_search_top_add(
    heap: &mut [W12SearchHit],
    count: Option<&mut i32>,
    candidate: Option<&W12SearchHit>,
) {
    let (Some(count), Some(candidate)) = (count, candidate) else {
        return;
    };
    let capacity = heap.len();
    if capacity == 0 {
        return;
    }
    let mut n = (*count).clamp(0, capacity as i32) as usize;
    if n < capacity {
        let mut i = n;
        n += 1;
        heap[i] = *candidate;
        while i > 0 {
            let parent = (i - 1) / 2;
            if !worse(&heap[i], &heap[parent]) {
                break;
            }
            heap.swap(i, parent);
            i = parent;
        }
        *count = n as i32;
        return;
    }
    if !better(candidate, &heap[0]) {
        return;
    }
    heap[0] = *candidate;
    let mut i = 0usize;
    loop {
        let left = i * 2 + 1;
        let right = left + 1;
        if left >= n {
            break;
        }
        let mut worst = left;
        if right < n && worse(&heap[right], &heap[left]) {
            worst = right;
        }
        if worse(&heap[i], &heap[worst]) {
            break;
        }
        heap.swap(i, worst);
        i = worst;
    }
}

/// Sorts `hits` with the best result first (insertion sort).
pub fn w12_search_top_sort(hits: &mut [W12SearchHit]) {
    for i in 1..hits.len() {
        let value = hits[i];
        let mut j = i;
        while j > 0 && better(&value, &hits[j - 1]) {
            hits[j] = hits[j - 1];
            j -= 1;
        }
        hits[j] = value;
    }
}

/// Deletes one character, or a word with `control_down`. Gives the new length and writes a NUL there. `length` is
/// limited to the length of `text`.
pub fn w12_search_backspace(text: &mut [u16], length: usize, control_down: bool) -> usize {
    let length = length.min(text.len());
    if length == 0 {
        return 0;
    }
    let mut cut = length;
    if control_down {
        while cut > 0 && is_space(text[cut - 1]) {
            cut -= 1;
        }
        while cut > 0 && !is_space(text[cut - 1]) {
            cut -= 1;
        }
    } else {
        cut -= 1;
    }
    text[cut] = 0;
    cut
}

/// Letters that differ between `a` and `b`: inserted, missing, wrong, or two swapped neighbours. Stops above `max`.
fn typos(a: &[u16], b: &[u16], max: usize) -> usize {
    if a.len().abs_diff(b.len()) > max {
        return max + 1;
    }
    let (mut before, mut prev) = (Vec::new(), (0..=b.len()).collect::<Vec<usize>>());
    for i in 1..=a.len() {
        let mut row = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            row[j] = (prev[j] + 1).min(row[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                let swapped: usize = before[j - 2];
                row[j] = row[j].min(swapped + 1);
            }
        }
        if row.iter().min().is_some_and(|m| *m > max) {
            return max + 1;
        }
        before = std::mem::replace(&mut prev, row);
    }
    prev[b.len()]
}

/// Score for a name that only fits when a slip of the finger is forgiven: `clacul` finds Calculator. One wrong
/// letter from 4 letters on, two from 8. The first letter must be right, which keeps out most nonsense. 0 = no match.
pub fn w12_search_fuzzy(name: &[u16], q: &W12SearchQuery) -> i32 {
    let name = until_nul(name);
    let n = q.length.max(0) as usize;
    let want = &q.lower[..n];
    let max = match n {
        0..=3 => return 0,
        4..=7 => 1,
        _ => 2,
    };
    let mut best = 0;
    for i in 0..name.len() {
        if is_sep(name[i]) || (i > 0 && !is_sep(name[i - 1])) || name[i] != want[0] {
            continue;
        }
        let rest = &name[i..];
        // The typed text may be the start of a longer word: compare with pieces of about its length.
        for len in n.saturating_sub(max)..=(n + max).min(rest.len()) {
            let d = typos(want, &rest[..len], max);
            if d <= max {
                best = best.max(340 - 60 * d as i32 - i.min(40) as i32 - i32::from(len != n) * 5);
            }
        }
    }
    best
}

/// Every opening counts half as much after this many days.
const HALF: f64 = 30.0;

/// One more opening at `day` (days since 1970). `before` is what this function gave for the openings until then.
///
/// The result is log2 of the sum of 2^(day / HALF) over all openings. It only depends on when something was opened, so
/// it stays right without being worked out again every day.
pub fn habit_add(before: Option<f32>, day: f64) -> f32 {
    let new = day / HALF;
    let Some(old) = before.map(f64::from) else { return new as f32 };
    let (more, less) = if old > new { (old, new) } else { (new, old) };
    (more + (less - more).exp2().ln_1p() / std::f64::consts::LN_2) as f32
}

/// How many openings of today `habit` is worth at `day`.
fn habit_worth(habit: f32, day: f64) -> f32 {
    ((f64::from(habit) - day / HALF).exp2()) as f32
}

/// Extra points for something that was opened before. Enough to lift a favourite above other names that match equally
/// well, never enough to beat a clearly better match.
pub fn habit_points(habit: f32, day: f64) -> i32 {
    (30.0 * (1.0 + habit_worth(habit, day)).log2()).min(90.0) as i32
}

/// Extra points for what was chosen before when the same was typed. Two choices lift it above a name that merely starts
/// with the typed text.
pub fn choice_points(habit: f32, day: f64) -> i32 {
    (180.0 * (1.0 + habit_worth(habit, day)).log2()).min(400.0) as i32
}
