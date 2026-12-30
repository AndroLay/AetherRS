//! How often and when a program was opened from Start. Only on this PC.

use aether_core::few::SortFew;
use aether_shell_rt::prelude::*;
use super::state::ST_HITS_Q;

/// Apps opened from Start: name in lower case, how often, and the last day (days since 1970). Kept in HKCU, at most
/// `USED_MAX`, only on this PC.
static USED: SyncCell<RefCell<Option<Vec<(String, u32, i64)>>>> = SyncCell::new(RefCell::new(None));
const USED_VALUE: &str = "StartUsed";
const USED_MAX: usize = 120;

fn day_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| (d.as_secs() / 86_400) as i64)
}

fn with_usage<R>(f: impl FnOnce(&mut Vec<(String, u32, i64)>) -> R) -> R {
    let mut g = USED.borrow_mut();
    let v = g.get_or_insert_with(|| {
        crate::reg::get_string(crate::reg::OUR_KEY, USED_VALUE)
            .unwrap_or_default()
            .split('\n')
            .filter_map(|l| {
                let mut p = l.rsplitn(3, '|');
                let day = p.next()?.parse().ok()?;
                let n = p.next()?.parse().ok()?;
                Some((p.next()?.to_string(), n, day))
            })
            .collect()
    });
    f(v)
}

pub(super) fn used_boost(name: &str) -> i32 {
    let low = name.to_lowercase();
    with_usage(|v| v.iter().find(|u| u.0 == low).map_or(0, |u| crate::search::w12_usage_boost(u.1, day_now() - u.2)))
}

/// An app was opened from Start.
pub(super) fn used_note(name: &str) {
    let low = name.to_lowercase().replace(['\n', '|'], " ");
    if low.trim().is_empty() {
        return;
    }
    let text = with_usage(|v| {
        match v.iter_mut().find(|u| u.0 == low) {
            Some(u) => (u.1, u.2) = (u.1.saturating_add(1), day_now()),
            None => v.push((low, 1, day_now())),
        }
        v.sort_few_by_key(|u| std::cmp::Reverse((u.2, u.1)));
        v.truncate(USED_MAX);
        v.iter().map(|u| format!("{}|{}|{}", u.0, u.1, u.2)).collect::<Vec<_>>().join("\n")
    });
    let _ = crate::reg::set_string(crate::reg::OUR_KEY, USED_VALUE, &text);
    ST_HITS_Q.borrow_mut().clear(); // the order may change for the same words
}
