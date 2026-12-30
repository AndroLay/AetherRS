//! What was opened from Start, and what was chosen for which words: it moves up in the results. Only on this PC.
//!
//! No names are kept. Every entry is a number made from the name (or from the typed text and the name), and one that says
//! how often and how lately. Settings can clear it.

use aether_shell_rt::prelude::*;
use aether_shell_core::search::{choice_points, habit_add, habit_points};
use super::state::ST_HITS_Q;

/// Something that can be opened, by a name that stays the same.
#[derive(Clone, Copy)]
pub(super) enum Thing<'a> {
    Program(&'a str),
    Setting(&'a str),
    /// The full path.
    File(&'a str),
}

#[derive(Clone, Copy)]
struct Habit {
    id: u64,
    /// See `habit_add`.
    worth: f32,
}

/// Read when something is typed, given back when Start closes.
static HABITS: SyncCell<RefCell<Option<Vec<Habit>>>> = SyncCell::new(RefCell::new(None));
const VALUE: &str = "StartHabits";
/// Until 0.7: "name|times|day" per line, programs only.
const OLD_VALUE: &str = "StartUsed";
/// At most so many are kept: 12 bytes each.
const MOST: usize = 400;

fn today() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() / 86_400.0)
}

/// FNV-1a. The numbers are kept, so this never changes.
fn mix(h: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(h, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3))
}

impl Thing<'_> {
    fn id(self) -> u64 {
        let (kind, name) = match self {
            Thing::Program(n) => (b'p', n),
            Thing::Setting(n) => (b's', n),
            Thing::File(n) => (b'f', n),
        };
        mix(mix(0xcbf2_9ce4_8422_2325, &[kind]), name.to_lowercase().as_bytes())
    }
}

/// The number for "this was chosen after `typed`", for the start of `typed` with one, two, three... letters.
fn chosen_ids(thing: u64, typed: &str) -> impl Iterator<Item = u64> + '_ {
    let mut h = mix(thing, &[0]);
    typed.char_indices().map(move |(at, c)| {
        h = mix(h, &typed.as_bytes()[at..at + c.len_utf8()]);
        h
    })
}

fn from_bytes(b: &[u8]) -> Vec<Habit> {
    let one = |c: &[u8; 12]| {
        let [a, b, c, d, e, f, g, h, w @ ..] = *c;
        Habit { id: u64::from_le_bytes([a, b, c, d, e, f, g, h]), worth: f32::from_le_bytes(w) }
    };
    b.as_chunks::<12>().0.iter().map(one).filter(|h| h.worth.is_finite()).take(MOST).collect()
}

fn to_bytes(v: &[Habit]) -> Vec<u8> {
    v.iter().flat_map(|h| h.id.to_le_bytes().into_iter().chain(h.worth.to_le_bytes())).collect()
}

/// What an earlier version has kept.
fn from_old(text: &str) -> Vec<Habit> {
    let one = |l: &str| {
        let mut p = l.rsplitn(3, '|');
        let day: f64 = p.next()?.parse().ok()?;
        let times: u32 = p.next()?.parse().ok()?;
        let worth = habit_add(None, day) + (times.max(1) as f32).log2();
        Some(Habit { id: Thing::Program(p.next()?).id(), worth })
    };
    text.split('\n').filter_map(one).take(MOST).collect()
}

fn with_habits<R>(f: impl FnOnce(&mut Vec<Habit>) -> R) -> R {
    use crate::reg::{OUR_KEY, get_binary, get_string};
    f(HABITS.borrow_mut().get_or_insert_with(|| match get_binary(OUR_KEY, VALUE) {
        Some(b) => from_bytes(&b),
        None => from_old(&get_string(OUR_KEY, OLD_VALUE).unwrap_or_default()),
    }))
}

/// One more opening. When the list is full, the one that is worth least makes room.
fn add(v: &mut Vec<Habit>, id: u64, day: f64) {
    if let Some(h) = v.iter_mut().find(|h| h.id == id) {
        h.worth = habit_add(Some(h.worth), day);
        return;
    }
    if v.len() >= MOST {
        if let Some((least, _)) = v.iter().enumerate().min_by(|a, b| a.1.worth.total_cmp(&b.1.worth)) {
            v.swap_remove(least);
        }
    }
    v.push(Habit { id, worth: habit_add(None, day) });
}

fn points_in(v: &[Habit], thing: u64, typed: &str, day: f64) -> (i32, i32) {
    let of = |id: u64| v.iter().find(|h| h.id == id).map(|h| h.worth);
    let chosen = chosen_ids(thing, typed).filter_map(of).map(|w| choice_points(w, day)).max().unwrap_or(0);
    (of(thing).map_or(0, |w| habit_points(w, day)), chosen)
}

fn plain(typed: &str) -> String {
    typed.trim().to_lowercase()
}

/// The score of a result with what is known from before. An exact name (1000 and more) stays on top; a guess after a
/// slip (`sure` = false) gets less.
pub(super) fn lifted(score: i32, thing: Thing, typed: &str, sure: bool) -> i32 {
    if score >= 1000 {
        return score;
    }
    let (often, chosen) = with_habits(|v| if v.is_empty() { (0, 0) } else { points_in(v, thing.id(), &plain(typed), today()) });
    (score + if sure { often } else { often / 3 } + chosen).min(999)
}

/// Something was opened from the results for `typed`.
pub(super) fn opened(thing: Thing, typed: &str) {
    let (id, day) = (thing.id(), today());
    let bytes = with_habits(|v| {
        add(v, id, day);
        if let Some(chosen) = chosen_ids(id, &plain(typed)).last() {
            add(v, chosen, day);
        }
        to_bytes(v)
    });
    if crate::reg::set_binary(crate::reg::OUR_KEY, VALUE, &bytes) {
        crate::reg::delete_value(crate::reg::OUR_KEY, OLD_VALUE);
    }
    ST_HITS_Q.borrow_mut().clear(); // the order may change for the same words
}

/// Start closes. The next search reads the list again, so clearing it in Settings counts at once.
pub(super) fn let_go() {
    HABITS.replace(None);
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: f64 = 20_800.0;

    #[test]
    fn a_choice_counts_for_the_same_words_and_for_longer_ones() {
        let (code, review) = (Thing::Program("Visual Studio Code").id(), Thing::Program("Code Review").id());
        let mut v = Vec::new();
        add(&mut v, code, DAY);
        add(&mut v, chosen_ids(code, "co").last().unwrap(), DAY);
        for typed in ["co", "code"] {
            assert!(points_in(&v, code, typed, DAY).1 > 0, "{typed}");
        }
        for typed in ["c", "studio", ""] {
            assert_eq!(points_in(&v, code, typed, DAY).1, 0, "{typed}");
        }
        assert_eq!(points_in(&v, review, "co", DAY), (0, 0));
    }

    #[test]
    fn the_list_survives_being_kept_and_never_grows_over_its_limit() {
        let mut v = Vec::new();
        for n in 0..MOST as u64 + 50 {
            add(&mut v, n, DAY + n as f64);
        }
        assert!(v.len() == MOST && v.iter().all(|h| h.id >= 50), "the oldest make room");
        let back = from_bytes(&to_bytes(&v));
        assert!(back.len() == MOST && back.iter().zip(&v).all(|(a, b)| a.id == b.id && a.worth == b.worth));
        assert!(from_bytes(&[1, 2, 3]).is_empty());
    }

    #[test]
    fn what_an_earlier_version_kept_still_counts() {
        let v = from_old("notepad|7|20800\nbroken\npaint|1|20700");
        assert_eq!(v.len(), 2);
        let points = |name| points_in(&v, Thing::Program(name).id(), "", DAY).0;
        assert!(points("Notepad") >= 89 && points("Paint") < 10);
    }
}
