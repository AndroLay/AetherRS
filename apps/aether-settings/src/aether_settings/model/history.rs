//! Settings > What changed: every setting that changed, by which program, and a way back.

use std::time::{Duration, UNIX_EPOCH};

use aether_core::ini_history::{read, steps, undo, Change};

use super::kinds::{act, keep, Act, Item, Kind, Page};
use super::store::Store;

pub const PAGE: &str = "history";
/// So many rows. The file has more.
const MOST_ROWS: usize = 60;

pub(crate) fn page_history() -> Page {
    Page {
        id: PAGE,
        icon: '\u{E81C}',
        tint: (100, 116, 139),
        section: 0,
        title: "What changed",
        subtitle: "Every setting that changed, when, and by which program. Passwords and accounts are never written down",
        items: Vec::new(),
    }
}

fn all(store: &Store) -> Vec<Vec<Change>> {
    steps(read(&aether_core::ini::IniStore::from_path(&store.ini)))
}

/// The rows, from what the file has now. `pages` know what the settings are called.
pub(crate) fn items(store: &Store, pages: &[Page]) -> Vec<Item> {
    let steps = all(store);
    if steps.is_empty() {
        return vec![act(Act::Tell, "Nothing yet", "From now on every change is listed here").i('\u{E73E}').g("Changes")];
    }
    let find = |c: &Change| pages.iter().flat_map(|p| &p.items).find(|i| i.sec.eq_ignore_ascii_case(&c.section) && i.key.eq_ignore_ascii_case(&c.key));
    let name = |c: &Change| match find(c) {
        Some(i) if !i.title.is_empty() => crate::lang::tr(i.title).to_string(),
        _ => format!("{}.{}", c.section, c.key),
    };
    steps
        .iter()
        .take(MOST_ROWS)
        .filter_map(|step| {
            let first = step.first()?;
            let when = aether_core::local_time::short(UNIX_EPOCH + Duration::from_secs(first.at));
            let (title, what) = match step.as_slice() {
                [c] => (name(c), format!("{} \u{2192} {}", value(find(c), &c.old), value(find(c), &c.new))),
                more => {
                    let names: Vec<String> = more.iter().take(4).map(name).collect();
                    let rest = if more.len() > names.len() { ", \u{2026}" } else { "" };
                    (crate::lang::tr(&format!("{} settings", more.len())).to_string(), format!("{}{rest}", names.join(", ")))
                }
            };
            let text = format!("{what}  \u{00B7}  {}  \u{00B7}  {when}", first.program);
            Some(act(Act::HistoryUndo(first.at), keep(&title), keep(&text)).i('\u{E81C}').g("Changes"))
        })
        .collect()
}

fn value(item: Option<&Item>, v: &Option<String>) -> String {
    let said = |s: &str| crate::lang::tr(s).to_string();
    let label = |opts: &[(&str, &str)], v: &str| opts.iter().find(|o| o.0.eq_ignore_ascii_case(v)).map(|o| said(o.1));
    let Some(v) = v.as_deref() else { return said("as usual") };
    let known = match item.map(|i| &i.kind) {
        Some(Kind::Toggle { .. }) => Some(said(if v == "0" { "Off" } else { "On" })),
        Some(Kind::Choice { opts, .. }) => label(opts, v),
        Some(Kind::Slider { unit, .. }) => Some(format!("{v}{unit}")),
        _ => None,
    };
    known.unwrap_or_else(|| {
        let short: String = v.chars().take(40).collect();
        if short.len() < v.len() { format!("{short}\u{2026}") } else { short }
    })
}

/// Puts back what this step changed.
pub(crate) fn put_back(store: &Store, at: u64) -> Result<String, String> {
    let steps = all(store);
    let step = steps.iter().find(|s| s[0].at == at).ok_or("This change is no longer in the list")?;
    let n = undo(&aether_core::ini::IniStore::from_path(&store.ini), step);
    if n == 0 {
        return Err("Changed again since then. Undo the newer change first".into());
    }
    store.clear_cache();
    let _ = super::store::notify_shell();
    Ok(if n == step.len() { "Put back".into() } else { "Put back, except for what was changed again since then".into() })
}
